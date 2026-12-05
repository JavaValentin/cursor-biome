//! Resolves Cursor model selections to configured provider models.
use crate::{
    cursor::protocol::proto::agent::v1 as pb,
    model::{
        parse_token_count, ModelLatency, ModelSpec, ReasoningSpec, SubagentKind,
        SubagentModelOverride,
    },
    Error, Result,
};

pub fn requested_model(request: &pb::AgentRunRequest) -> Result<ModelSpec> {
    let details = request.model_details.as_ref();
    let model = if let Some(requested) = request.requested_model.as_ref() {
        from_requested(requested, details)?
    } else if let Some(model_id) = details
        .map(|model| model.model_id.as_str())
        .filter(|model| !model.is_empty())
    {
        ModelSpec {
            model_id: model_id.into(),
            display_name: details
                .map(|model| model.display_name.clone())
                .filter(|name| !name.is_empty()),
            reasoning: ReasoningSpec {
                enabled: details.is_some_and(|model| model.thinking_details.is_some()),
                effort: None,
            },
            latency: ModelLatency::Standard,
            max_output_tokens: None,
            context_window_tokens: None,
            temperature: None,
            reasoning_explicit: false,
            supports_image_generation: false,
            extra_params: serde_json::json!({}),
        }
    } else {
        return Err(Error::Protocol("Cursor Run does not select a model".into()));
    };
    Ok(model)
}

pub fn overrides(
    request: &pb::AgentRunRequest,
) -> Result<Vec<(SubagentKind, SubagentModelOverride)>> {
    request
        .subagent_model_overrides
        .iter()
        .map(|value| {
            use pb::subagent_model_override::Selection;
            let kind = subagent_kind(&value.subagent_type);
            let selection = match value.selection.as_ref() {
                Some(Selection::Model(model)) => {
                    if model.model_id == "default" {
                        SubagentModelOverride::Inherit
                    } else {
                        SubagentModelOverride::Explicit(from_requested(model, None)?)
                    }
                }
                Some(Selection::Inherit(true)) => SubagentModelOverride::Inherit,
                Some(Selection::Disabled(true)) => SubagentModelOverride::Disabled,
                None | Some(Selection::Inherit(false) | Selection::Disabled(false)) => {
                    return Err(Error::Protocol(format!(
                        "Cursor subagent model override {} has no active selection",
                        value.subagent_type
                    )))
                }
            };
            Ok((kind, selection))
        })
        .collect()
}

pub fn subagent_kind(value: &str) -> SubagentKind {
    if value == "generalPurpose" {
        SubagentKind::GeneralPurpose
    } else {
        SubagentKind::Named(value.into())
    }
}

fn from_requested(
    model: &pb::RequestedModel,
    details: Option<&pb::ModelDetails>,
) -> Result<ModelSpec> {
    let mut spec = ModelSpec {
        model_id: model.model_id.clone(),
        display_name: details
            .map(|model| model.display_name.clone())
            .filter(|name| !name.is_empty()),
        reasoning: ReasoningSpec {
            enabled: model.max_mode
                || details.is_some_and(|model| model.thinking_details.is_some()),
            effort: None,
        },
        latency: ModelLatency::Standard,
        max_output_tokens: None,
        context_window_tokens: None,
        temperature: None,
        reasoning_explicit: false,
        supports_image_generation: false,
        extra_params: serde_json::json!({}),
    };
    for parameter in &model.parameters {
        match parameter.id.as_str() {
            "effort" | "reasoning" => {
                let effort = parameter.value.trim();
                spec.reasoning.effort =
                    (effort != "none" && !effort.is_empty()).then(|| effort.to_string());
                spec.reasoning.enabled |= spec.reasoning.effort.is_some();
            }
            "thinking" => {
                spec.reasoning.enabled = parse_bool(parameter)?;
                spec.reasoning_explicit = true;
            }
            "fast" => {
                if parse_bool(parameter)? {
                    spec.latency = ModelLatency::Fast(String::new());
                }
            }
            "context" => {
                spec.context_window_tokens =
                    Some(parse_token_count(&parameter.value).ok_or_else(|| {
                        Error::Protocol(format!(
                            "invalid Cursor context token count: {}",
                            parameter.value
                        ))
                    })?);
            }
            "temperature" => {
                let value = parameter.value.trim().parse::<f64>().map_err(|_| {
                    Error::Protocol(format!("invalid Cursor temperature: {}", parameter.value))
                })?;
                if !(0.0..=2.0).contains(&value) {
                    return Err(Error::Protocol(format!(
                        "Cursor temperature out of range: {}",
                        parameter.value
                    )));
                }
                spec.temperature = Some(value);
            }
            "max_output_tokens" => {
                let value = parse_token_count(parameter.value.trim()).ok_or_else(|| {
                    Error::Protocol(format!(
                        "invalid Cursor max output tokens: {}",
                        parameter.value
                    ))
                })?;
                spec.max_output_tokens = Some(value);
            }
            _ => {}
        }
    }
    Ok(spec)
}

fn parse_bool(parameter: &pb::requested_model::ModelParameterValue) -> Result<bool> {
    match parameter.value.as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(Error::Protocol(format!(
            "invalid Cursor boolean model parameter {}={}",
            parameter.id, parameter.value
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_unknown_cursor_model_parameters() {
        let requested = pb::RequestedModel {
            model_id: "test-model".into(),
            parameters: vec![pb::requested_model::ModelParameterValue {
                id: "optimize_for".into(),
                value: "quality".into(),
            }],
            ..Default::default()
        };

        let model = from_requested(&requested, None).expect("unknown parameter should be ignored");

        assert_eq!(model.model_id, "test-model");
        assert_eq!(model.latency, ModelLatency::Standard);
        assert!(!model.reasoning.enabled);
    }

    #[test]
    fn cursor_selection_compiles_every_published_parameter() {
        let requested = pb::RequestedModel {
            model_id: "test-model".into(),
            parameters: vec![
                pb::requested_model::ModelParameterValue {
                    id: "context".into(),
                    value: "500k".into(),
                },
                pb::requested_model::ModelParameterValue {
                    id: "reasoning".into(),
                    value: "xhigh".into(),
                },
                pb::requested_model::ModelParameterValue {
                    id: "fast".into(),
                    value: "true".into(),
                },
                pb::requested_model::ModelParameterValue {
                    id: "temperature".into(),
                    value: "0.35".into(),
                },
                pb::requested_model::ModelParameterValue {
                    id: "max_output_tokens".into(),
                    value: "32000".into(),
                },
                pb::requested_model::ModelParameterValue {
                    id: "thinking".into(),
                    value: "false".into(),
                },
            ],
            ..Default::default()
        };

        let spec = from_requested(&requested, None).expect("selection compiles");

        assert_eq!(spec.context_window_tokens, Some(500_000));
        assert_eq!(spec.reasoning.effort.as_deref(), Some("xhigh"));
        assert!(matches!(spec.latency, ModelLatency::Fast(_)));
        assert_eq!(spec.temperature, Some(0.35));
        assert_eq!(spec.max_output_tokens, Some(32_000));
        assert!(spec.reasoning_explicit);
        assert!(!spec.reasoning.enabled);
    }

    #[test]
    fn an_out_of_range_temperature_is_rejected_rather_than_sent() {
        let requested = pb::RequestedModel {
            model_id: "test-model".into(),
            parameters: vec![pb::requested_model::ModelParameterValue {
                id: "temperature".into(),
                value: "9".into(),
            }],
            ..Default::default()
        };
        assert!(from_requested(&requested, None).is_err());
    }
}
