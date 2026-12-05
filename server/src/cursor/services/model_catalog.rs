//! Publishes the configured model catalog to Cursor.
use axum::{
    body::{Body, Bytes},
    extract::{Extension, State},
    http::{header, HeaderValue, Request, Response, StatusCode},
};
use bytes::{BufMut, BytesMut};
use prost::Message;

use crate::{
    api::cursor::proxy::{self, CursorProxy},
    cursor::{protocol::proto::agent::v1 as agent, transport::TransportRegistry},
    model::{format_token_count, ModelConfig},
    plugin::PluginModelDescriptor,
    Error, Result,
};

#[derive(Clone, PartialEq, Message)]
struct AvailableModelsAddition {
    #[prost(string, repeated, tag = "1")]
    model_names: Vec<String>,
    #[prost(message, repeated, tag = "2")]
    models: Vec<AvailableModel>,
}

#[derive(Clone, PartialEq, Message)]
struct AvailableModel {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(bool, tag = "2")]
    default_on: bool,
    #[prost(bool, optional, tag = "5")]
    supports_agent: Option<bool>,
    #[prost(int32, optional, tag = "6")]
    degradation_status: Option<i32>,
    #[prost(message, optional, tag = "8")]
    tooltip_data: Option<TooltipData>,
    #[prost(bool, optional, tag = "9")]
    supports_thinking: Option<bool>,
    #[prost(bool, optional, tag = "10")]
    supports_images: Option<bool>,
    #[prost(bool, optional, tag = "14")]
    supports_max_mode: Option<bool>,
    #[prost(string, optional, tag = "17")]
    client_display_name: Option<String>,
    #[prost(string, optional, tag = "18")]
    server_model_name: Option<String>,
    #[prost(bool, optional, tag = "19")]
    supports_non_max_mode: Option<bool>,
    #[prost(message, optional, tag = "20")]
    tooltip_data_for_max_mode: Option<TooltipData>,
    #[prost(bool, optional, tag = "21")]
    is_recommended_for_background_composer: Option<bool>,
    #[prost(bool, optional, tag = "22")]
    supports_plan_mode: Option<bool>,
    #[prost(string, optional, tag = "24")]
    inputbox_short_model_name: Option<String>,
    #[prost(bool, optional, tag = "25")]
    supports_sandboxing: Option<bool>,
    #[prost(bool, optional, tag = "26")]
    supports_cmd_k: Option<bool>,
    #[prost(message, repeated, tag = "29")]
    parameter_definitions: Vec<ModelParameterDefinition>,
    #[prost(message, repeated, tag = "30")]
    variants: Vec<ModelVariant>,
    #[prost(string, repeated, tag = "36")]
    legacy_slugs: Vec<String>,
    #[prost(int32, optional, tag = "38")]
    named_model_section_index: Option<i32>,
    #[prost(string, optional, tag = "41")]
    vendor_name: Option<String>,
    #[prost(message, optional, tag = "42")]
    vendor: Option<AvailableModelVendor>,
    #[prost(message, repeated, tag = "48")]
    model_picker_badges: Vec<ModelPickerBadge>,
}

#[derive(Clone, PartialEq, Message)]
struct TooltipData {
    #[prost(string, optional, tag = "7")]
    markdown_content: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelParameterDefinition {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, optional, tag = "3")]
    markdown_tooltip: Option<String>,
    #[prost(message, optional, tag = "4")]
    parameter_type: Option<ModelParameterType>,
    #[prost(bool, optional, tag = "5")]
    is_cycleable_by_hotkey: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelParameterType {
    #[prost(message, optional, tag = "1")]
    boolean_parameter: Option<BooleanParameter>,
    #[prost(message, optional, tag = "2")]
    enum_parameter: Option<EnumParameter>,
}

#[derive(Clone, PartialEq, Message)]
struct BooleanParameter {
    #[prost(message, repeated, tag = "1")]
    values: Vec<BooleanParameterValue>,
}

#[derive(Clone, PartialEq, Message)]
struct BooleanParameterValue {
    #[prost(string, tag = "1")]
    value: String,
    #[prost(string, optional, tag = "2")]
    display_name: Option<String>,
    #[prost(bool, optional, tag = "3")]
    increases_model_cost: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct EnumParameter {
    #[prost(message, repeated, tag = "1")]
    values: Vec<EnumParameterValue>,
}

#[derive(Clone, PartialEq, Message)]
struct EnumParameterValue {
    #[prost(string, tag = "1")]
    value: String,
    #[prost(string, optional, tag = "2")]
    display_name: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelVariant {
    #[prost(message, repeated, tag = "1")]
    parameter_values: Vec<ModelParameterValue>,
    #[prost(string, tag = "2")]
    display_name: String,
    #[prost(bool, tag = "3")]
    is_max_mode: bool,
    #[prost(bool, optional, tag = "4")]
    is_default_max_config: Option<bool>,
    #[prost(bool, optional, tag = "5")]
    is_default_non_max_config: Option<bool>,
    #[prost(message, optional, tag = "6")]
    tooltip_data: Option<TooltipData>,
    #[prost(string, optional, tag = "8")]
    display_name_outside_picker: Option<String>,
    #[prost(string, optional, tag = "9")]
    variant_string_representation: Option<String>,
    #[prost(string, optional, tag = "11")]
    legacy_slug: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelParameterValue {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    value: String,
}

#[derive(Clone, PartialEq, Message)]
struct ModelPickerBadge {
    #[prost(string, tag = "1")]
    label: String,
    #[prost(int32, tag = "2")]
    variant: i32,
    #[prost(bool, tag = "3")]
    dismiss_on_selection: bool,
}

#[derive(Clone, PartialEq, Message)]
struct AvailableModelVendor {
    #[prost(int32, tag = "1")]
    id: i32,
    #[prost(string, tag = "2")]
    display_name: String,
}

#[derive(Clone, PartialEq, Message)]
struct UsableModelsAddition {
    #[prost(message, repeated, tag = "1")]
    models: Vec<agent::ModelDetails>,
}

#[derive(Clone, PartialEq, Message)]
struct DefaultModelResponse {
    #[prost(string, tag = "1")]
    model: String,
    #[prost(string, tag = "2")]
    thinking_model: String,
    #[prost(bool, tag = "3")]
    max_mode: bool,
    #[prost(string, tag = "4")]
    next_default_set_date: String,
}

#[derive(Clone, PartialEq, Message)]
struct DefaultModelNudgeDataResponse {
    #[prost(string, tag = "1")]
    nudge_date: String,
    #[prost(bool, tag = "2")]
    should_default_switch_on_new_chat: bool,
    #[prost(string, repeated, tag = "3")]
    models_with_no_default_switch: Vec<String>,
    #[prost(string, tag = "4")]
    conversion_model_override: String,
}

const CLI_LOCAL_MODEL_API_KEY: &str = "cursor-byok-local";

const EFFORT_LABELS: [(&str, &str); 5] = [
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra High"),
    ("max", "Max"),
];

/// How a popup control is rendered and what value Cursor sends back.
enum AxisKind {
    Enum,
    Boolean,
}

/// One popup axis: a Cursor parameter definition plus the values it offers.
struct Axis {
    id: &'static str,
    name: &'static str,
    tooltip: &'static str,
    kind: AxisKind,
    cycleable: bool,
    /// `(sent value, display label)`, in catalog order.
    values: Vec<(String, String)>,
    default: String,
}

/// Builds the popup axes a model actually supports. Options disabled at the
/// model level contribute no axis, so Cursor never shows a dead control.
fn model_axes(model: &ModelConfig) -> Vec<Axis> {
    let options = &model.popup_options;
    let mut axes = Vec::new();

    let contexts = options.catalog_contexts();
    if !contexts.is_empty() {
        let values = contexts
            .iter()
            .map(|tokens| (tokens.to_string(), format_token_count(*tokens)))
            .collect::<Vec<_>>();
        let default = match options.context_mode {
            crate::model::ContextMode::Single => values[0].0.clone(),
            crate::model::ContextMode::Select => values[0].0.clone(),
        };
        axes.push(Axis {
            id: "context",
            name: "Context",
            tooltip: "Context size used to trigger conversation compaction.",
            kind: AxisKind::Enum,
            cycleable: false,
            values,
            default,
        });
    }

    if options.effort_enabled && !options.efforts.is_empty() {
        let values = options
            .efforts
            .iter()
            .map(|effort| {
                let label = effort_label(effort);
                (effort.clone(), label)
            })
            .collect::<Vec<_>>();
        let default = saved_effort(model)
            .filter(|effort| options.efforts.iter().any(|known| known == effort))
            .unwrap_or_else(|| preferred_effort(&options.efforts));
        axes.push(Axis {
            id: "reasoning",
            name: "Effort",
            tooltip: "Effort the model uses to generate its response.",
            kind: AxisKind::Enum,
            cycleable: true,
            values,
            default,
        });
    }

    if options.fast_enabled {
        axes.push(boolean_axis_with_value(
            "fast",
            "Fast",
            "Significantly faster but consumes more usage",
            false,
            &options.fast_value,
        ));
    }

    if options.temperature_enabled {
        let mut values = options
            .temperature_options
            .iter()
            .map(|value| (format_value(*value), format_value(*value)))
            .collect::<Vec<_>>();
        if let Some(default) = options.temperature_default {
            let default = format_value(default);
            if !values.iter().any(|(value, _)| value == &default) {
                values.push((default.clone(), default.clone()));
            }
        }
        if !values.is_empty() {
            let default = options
                .temperature_default
                .map(format_value)
                .unwrap_or_else(|| values[0].0.clone());
            axes.push(Axis {
                id: "temperature",
                name: "Temperature",
                tooltip: "Sampling temperature sent to the provider.",
                kind: AxisKind::Enum,
                cycleable: false,
                values,
                default,
            });
        }
    }

    if options.max_output_tokens_enabled && !options.max_output_token_options.is_empty() {
        let values = options
            .max_output_token_options
            .iter()
            .map(|tokens| (tokens.to_string(), format_token_count(*tokens)))
            .collect::<Vec<_>>();
        let default = options
            .max_output_tokens_default
            .map(|tokens| tokens.to_string())
            .filter(|value| values.iter().any(|(sent, _)| sent == value))
            .unwrap_or_else(|| values[0].0.clone());
        axes.push(Axis {
            id: "max_output_tokens",
            name: "Max output tokens",
            tooltip: "Upper bound on tokens the model may generate.",
            kind: AxisKind::Enum,
            cycleable: false,
            values,
            default,
        });
    }

    if options.reasoning_enabled {
        let mut axis = boolean_axis(
            "thinking",
            "Reasoning",
            "Whether the model may reason before answering.",
            options.reasoning_default,
        );
        axis.default = options.reasoning_default.to_string();
        axes.push(axis);
    }

    axes
}

/// Default axes shared by plugin models: Context × Effort × Fast × Reasoning.
fn plugin_axes() -> Vec<Axis> {
    let options = crate::model::PopupOptions::default();
    let mut axes = vec![Axis {
        id: "context",
        name: "Context",
        tooltip: "Context size used to trigger conversation compaction.",
        kind: AxisKind::Enum,
        cycleable: false,
        values: crate::model::DEFAULT_CONTEXTS
            .iter()
            .map(|tokens| (tokens.to_string(), format_token_count(*tokens)))
            .collect(),
        default: crate::model::DEFAULT_CONTEXTS[0].to_string(),
    }];
    axes.push(Axis {
        id: "reasoning",
        name: "Effort",
        tooltip: "Effort the model uses to generate its response.",
        kind: AxisKind::Enum,
        cycleable: true,
        values: EFFORT_LABELS
            .iter()
            .map(|(value, label)| ((*value).to_owned(), (*label).to_owned()))
            .collect(),
        default: "high".into(),
    });
    axes.push(boolean_axis(
        "fast",
        "Fast",
        "Significantly faster but consumes more usage",
        false,
    ));
    axes.push(boolean_axis(
        "thinking",
        "Reasoning",
        "Whether the model may reason before answering",
        options.reasoning_default,
    ));
    axes
}

fn boolean_axis(
    id: &'static str,
    name: &'static str,
    tooltip: &'static str,
    default: bool,
) -> Axis {
    boolean_axis_with_value(id, name, tooltip, default, "true")
}

/// A boolean toggle whose "on" value is provider-defined (`fast`, `priority`,
/// `flex`, …). `on_value` is what the provider receives for the on state.
fn boolean_axis_with_value(
    id: &'static str,
    name: &'static str,
    tooltip: &'static str,
    default: bool,
    _on_value: &str,
) -> Axis {
    Axis {
        id,
        name,
        tooltip,
        kind: AxisKind::Boolean,
        cycleable: false,
        values: vec![
            ("false".into(), String::new()),
            ("true".into(), name.into()),
        ],
        default: default.to_string(),
    }
}

fn effort_label(effort: &str) -> String {
    EFFORT_LABELS
        .into_iter()
        .find(|(value, _)| *value == effort)
        .map(|(_, label)| label.to_owned())
        .unwrap_or_else(|| effort.to_owned())
}

fn saved_effort(model: &ModelConfig) -> Option<String> {
    match model.model_type {
        crate::model::ModelType::OpenAi => model.reasoning_effort.clone(),
        crate::model::ModelType::Anthropic => model.anthropic_thinking_effort.clone(),
    }
}

/// Picks the middle effort when the model has no saved preference.
fn preferred_effort(efforts: &[String]) -> String {
    if efforts.iter().any(|effort| effort == "high") {
        return "high".into();
    }
    efforts
        .get(efforts.len() / 2)
        .cloned()
        .unwrap_or_else(|| "medium".into())
}

fn format_value(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        let trimmed = format!("{value:.3}");
        trimmed
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

/// `group_name` sentinel used by the desktop to disable a model without
/// deleting its configuration.
const DISABLED_GROUP: &str = "__disabled__";

fn enabled_models(models: Vec<ModelConfig>) -> Vec<ModelConfig> {
    models
        .into_iter()
        .filter(|model| model.group_name.as_deref() != Some(DISABLED_GROUP))
        .collect()
}

pub async fn available_models(
    State(registry): State<TransportRegistry>,
    Extension(proxy): Extension<CursorProxy>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let models = enabled_models(registry.store().models().await?);
    let plugin_models = match registry.plugins() {
        Some(plugins) => plugins.configured_models().await,
        None => Vec::new(),
    };
    tracing::info!(
        model_count = models.len(),
        plugin_model_count = plugin_models.len(),
        "appending BYOK models to Cursor AvailableModels"
    );
    let mut available_models = models.iter().map(available_model).collect::<Vec<_>>();
    available_models.extend(plugin_models.iter().map(available_plugin_model));
    let local = AvailableModelsAddition {
        model_names: models
            .iter()
            .map(|model| model.model_hash.clone())
            .chain(plugin_models.iter().map(|model| model.id.clone()))
            .collect(),
        models: available_models,
    }
    .encode_to_vec();
    let hide_builtin = registry
        .store()
        .model_catalog_settings()
        .await?
        .hide_builtin_models;
    match proxy::forward_buffered(&proxy, request).await {
        Ok(upstream) => merge_response(upstream, local, hide_builtin),
        Err(error) => {
            tracing::warn!(%error, "Cursor AvailableModels upstream unavailable; using local catalog");
            Ok(local_response(local))
        }
    }
}

pub async fn usable_models(
    State(registry): State<TransportRegistry>,
    Extension(proxy): Extension<CursorProxy>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let models = enabled_models(registry.store().models().await?);
    let plugin_models = match registry.plugins() {
        Some(plugins) => plugins.configured_models().await,
        None => Vec::new(),
    };
    tracing::info!(
        model_count = models.len(),
        plugin_model_count = plugin_models.len(),
        "appending BYOK models to Cursor GetUsableModels"
    );
    let local = UsableModelsAddition {
        models: models
            .iter()
            .map(usable_model)
            .chain(plugin_models.iter().map(usable_plugin_model))
            .collect(),
    }
    .encode_to_vec();
    let hide_builtin = registry
        .store()
        .model_catalog_settings()
        .await?
        .hide_builtin_models;
    match proxy::forward_buffered(&proxy, request).await {
        Ok(upstream) => merge_response(upstream, local, hide_builtin),
        Err(error) => {
            tracing::warn!(%error, "Cursor GetUsableModels upstream unavailable; using local catalog");
            Ok(local_response(local))
        }
    }
}

pub async fn default_model_for_cli(
    State(registry): State<TransportRegistry>,
) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        agent::GetDefaultModelForCliResponse {
            model: default_model_details(&models, &plugin_models),
        }
        .encode_to_vec(),
    ))
}

pub async fn default_model(State(registry): State<TransportRegistry>) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        default_model_response(&models, &plugin_models).encode_to_vec(),
    ))
}

pub async fn default_model_nudge(
    State(registry): State<TransportRegistry>,
) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        default_model_nudge_response(&models, &plugin_models).encode_to_vec(),
    ))
}

async fn configured_plugin_models(registry: &TransportRegistry) -> Vec<PluginModelDescriptor> {
    match registry.plugins() {
        Some(plugins) => plugins.configured_models().await,
        None => Vec::new(),
    }
}

fn default_model_details(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
) -> Option<agent::ModelDetails> {
    models
        .first()
        .map(usable_model)
        .or_else(|| plugin_models.first().map(usable_plugin_model))
}

fn default_model_id<'a>(
    models: &'a [ModelConfig],
    plugin_models: &'a [PluginModelDescriptor],
) -> &'a str {
    models
        .first()
        .map(|model| model.model_hash.as_str())
        .or_else(|| plugin_models.first().map(|model| model.id.as_str()))
        .unwrap_or_default()
}

fn default_model_response(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
) -> DefaultModelResponse {
    let model = default_model_id(models, plugin_models).to_owned();
    DefaultModelResponse {
        thinking_model: model.clone(),
        model,
        max_mode: false,
        next_default_set_date: String::new(),
    }
}

fn default_model_nudge_response(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
) -> DefaultModelNudgeDataResponse {
    DefaultModelNudgeDataResponse {
        nudge_date: "0".into(),
        should_default_switch_on_new_chat: false,
        models_with_no_default_switch: models
            .iter()
            .map(|model| model.model_hash.clone())
            .chain(plugin_models.iter().map(|model| model.id.clone()))
            .collect(),
        conversion_model_override: String::new(),
    }
}

fn merge_response(
    upstream: proxy::BufferedResponse,
    extra: Vec<u8>,
    hide_builtin: bool,
) -> Result<Response<Body>> {
    if !upstream.status.is_success() {
        tracing::warn!(status = %upstream.status, "Cursor model catalog upstream rejected request; using local catalog");
        return Ok(local_response(extra));
    }
    let (framed, payload) = unary_payload(&upstream.body)?;
    // "Hide built-in models" means exactly that: publish only this gateway's
    // models, dropping everything the Cursor account would otherwise list.
    if hide_builtin {
        return Ok(if framed {
            let mut body = BytesMut::with_capacity(5 + extra.len());
            body.put_u8(0);
            body.put_u32(extra.len() as u32);
            body.extend_from_slice(&extra);
            upstream.with_body(body.freeze())
        } else {
            upstream.with_body(Bytes::from(extra))
        });
    }
    let body = if framed {
        let mut merged = BytesMut::with_capacity(5 + payload.len() + extra.len());
        merged.put_u8(0);
        merged.put_u32((payload.len() + extra.len()) as u32);
        merged.extend_from_slice(payload);
        merged.extend_from_slice(&extra);
        merged.freeze()
    } else {
        let mut merged = BytesMut::with_capacity(payload.len() + extra.len());
        merged.extend_from_slice(payload);
        merged.extend_from_slice(&extra);
        merged.freeze()
    };
    Ok(upstream.with_body(body))
}

fn local_response(body: Vec<u8>) -> Response<Body> {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/proto"),
    );
    response
}

fn unary_payload(body: &Bytes) -> Result<(bool, &[u8])> {
    if body.len() < 5 {
        return Ok((false, body));
    }
    let flags = body[0];
    let length = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
    if length != body.len() - 5 {
        return Ok((false, body));
    }
    if flags != 0 {
        return Err(Error::Protocol(format!(
            "cannot merge compressed or terminal model catalog frame: flags={flags}"
        )));
    }
    Ok((true, &body[5..]))
}

fn available_model(model: &ModelConfig) -> AvailableModel {
    let axes = model_axes(model);
    let tooltip = model_tooltip(model);
    let variants = model_variants(
        &model.model_hash,
        &model.display_name,
        &tooltip,
        &axes,
        model.popup_options.verbose_variant_names,
    );
    let legacy_slugs = variants
        .iter()
        .filter_map(|variant| variant.legacy_slug.clone())
        .collect();
    // `supports_thinking` drives Cursor's bare reasoning indicator and must stay
    // true for OpenAI Chat, which reasons through `reasoning_effort` alone and
    // has no separate toggle to publish.
    let supports_reasoning =
        model.popup_options.reasoning_enabled || model.popup_options.effort_enabled;
    AvailableModel {
        name: model.model_hash.clone(),
        default_on: true,
        supports_agent: Some(true),
        degradation_status: Some(0),
        tooltip_data: Some(tooltip.clone()),
        supports_thinking: Some(supports_reasoning),
        supports_images: Some(true),
        supports_max_mode: Some(true),
        client_display_name: Some(model.display_name.clone()),
        server_model_name: Some(model.model_hash.clone()),
        supports_non_max_mode: Some(true),
        tooltip_data_for_max_mode: Some(tooltip),
        is_recommended_for_background_composer: Some(false),
        supports_plan_mode: Some(true),
        inputbox_short_model_name: Some(model.display_name.clone()),
        supports_sandboxing: Some(true),
        supports_cmd_k: Some(false),
        parameter_definitions: model_parameters(&axes),
        variants,
        legacy_slugs,
        named_model_section_index: Some(1),
        vendor_name: Some("cursor".into()),
        vendor: Some(AvailableModelVendor {
            id: 6,
            display_name: "Cursor".into(),
        }),
        model_picker_badges: vec![ModelPickerBadge {
            label: model
                .group_name
                .clone()
                .unwrap_or_else(|| provider_host(&model.base_url)),
            variant: 1,
            dismiss_on_selection: false,
        }],
    }
}

fn provider_host(base_url: &str) -> String {
    reqwest::Url::parse(base_url.trim())
        .ok()
        .and_then(|url| url.host_str().map(str::to_lowercase))
        .unwrap_or_else(|| base_url.trim().into())
}

fn model_parameters(axes: &[Axis]) -> Vec<ModelParameterDefinition> {
    axes.iter()
        .map(|axis| ModelParameterDefinition {
            id: axis.id.into(),
            name: axis.name.into(),
            markdown_tooltip: Some(axis.tooltip.into()),
            parameter_type: Some(ModelParameterType {
                boolean_parameter: matches!(axis.kind, AxisKind::Boolean).then(|| {
                    BooleanParameter {
                        values: axis
                            .values
                            .iter()
                            .map(|(value, display_name)| BooleanParameterValue {
                                value: value.clone(),
                                display_name: (!display_name.is_empty())
                                    .then(|| display_name.clone()),
                                increases_model_cost: (value == "true").then_some(true),
                            })
                            .collect(),
                    }
                }),
                enum_parameter: matches!(axis.kind, AxisKind::Enum).then(|| EnumParameter {
                    values: axis
                        .values
                        .iter()
                        .map(|(value, display_name)| EnumParameterValue {
                            value: value.clone(),
                            display_name: Some(display_name.clone()),
                        })
                        .collect(),
                }),
            }),
            is_cycleable_by_hotkey: Some(axis.cycleable),
        })
        .collect()
}

/// Enumerates every combination of the model's axes. Cursor uses the variant
/// representing the default selection when the popup is first opened.
fn model_variants(
    name: &str,
    display_name: &str,
    tooltip: &TooltipData,
    axes: &[Axis],
    verbose_names: bool,
) -> Vec<ModelVariant> {
    let combinations = axis_combinations(axes);
    combinations
        .into_iter()
        .map(|selection| {
            model_variant(name, display_name, tooltip, axes, &selection, verbose_names)
        })
        .collect()
}

/// Cartesian product of each axis's values as `(axis id, sent value)` pairs.
fn axis_combinations(axes: &[Axis]) -> Vec<Vec<(&'static str, String)>> {
    let mut result: Vec<Vec<(&'static str, String)>> = vec![Vec::new()];
    for axis in axes {
        let mut next = Vec::with_capacity(result.len() * axis.values.len());
        for prefix in &result {
            for (value, _) in &axis.values {
                let mut selection = prefix.clone();
                selection.push((axis.id, value.clone()));
                next.push(selection);
            }
        }
        result = next;
    }
    result
}

fn model_variant(
    name: &str,
    display_name: &str,
    tooltip: &TooltipData,
    axes: &[Axis],
    selection: &[(&'static str, String)],
    verbose_names: bool,
) -> ModelVariant {
    let is_default = axes.iter().all(|axis| {
        selection
            .iter()
            .any(|(id, value)| *id == axis.id && *value == axis.default)
    });
    let mut suffix = Vec::new();
    for axis in axes {
        let Some((_, value)) = selection.iter().find(|(id, _)| *id == axis.id) else {
            continue;
        };
        if *value == axis.default {
            continue;
        }
        let label = axis
            .values
            .iter()
            .find(|(sent, _)| sent == value)
            .map(|(_, label)| label.clone())
            .unwrap_or_default();
        if !label.is_empty() {
            suffix.push(label);
        }
    }
    if !verbose_names {
        // Compact mode: the picker shows only the model name, so a long
        // "Fable 5.2 Extra High Fast" label never crowds the list.
        suffix.clear();
    }
    let suffix = suffix.join(" ");
    let display_name = if suffix.is_empty() {
        display_name.to_owned()
    } else {
        format!(
            "{display_name} <span style=\"color: var(--cursor-text-tertiary);\">{suffix}</span>"
        )
    };
    let parameter_values = selection
        .iter()
        .map(|(id, value)| ModelParameterValue {
            id: (*id).into(),
            value: value.clone(),
        })
        .collect::<Vec<_>>();
    let variant_string = selection
        .iter()
        .map(|(id, value)| format!("{id}={value}"))
        .collect::<Vec<_>>()
        .join(",");
    let slug = selection
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(id, value)| format!("{id}-{value}"))
        .collect::<Vec<_>>()
        .join("-");
    ModelVariant {
        parameter_values,
        display_name: display_name.clone(),
        is_max_mode: false,
        is_default_max_config: is_default.then_some(true),
        is_default_non_max_config: is_default.then_some(true),
        tooltip_data: Some(tooltip.clone()),
        display_name_outside_picker: Some(display_name),
        variant_string_representation: Some(format!("{name}[{variant_string}]")),
        legacy_slug: Some(format!("{name}-{slug}")),
    }
}

/// Builds the model-card description Cursor renders in its popup.
///
/// The user-authored note leads, followed by the facts Cursor normally shows
/// for its own models (context window, reasoning level, upstream id).
fn model_tooltip(model: &ModelConfig) -> TooltipData {
    let mut lines: Vec<String> = Vec::new();
    let note = model.tooltip_data.trim();
    if !note.is_empty() {
        lines.push(note.to_owned());
    }
    if let Some(context) = model.context_window_tokens {
        lines.push(format!("{} context window", format_token_count(context)));
    }
    if let Some(effort) = saved_effort(model) {
        lines.push(format!("Effort: {}", effort_label(&effort)));
    }
    if model.model_id != model.display_name && !model.model_id.trim().is_empty() {
        lines.push(format!("Model: {}", model.model_id));
    }
    TooltipData {
        markdown_content: Some(lines.join(
            "  
",
        )),
    }
}

fn available_plugin_model(model: &PluginModelDescriptor) -> AvailableModel {
    let tooltip = TooltipData {
        markdown_content: model.description.clone(),
    };
    // Plugin models share the host's default axes; plugins do not declare them.
    let axes = plugin_axes();
    let variants = model_variants(&model.id, &model.display_name, &tooltip, &axes, true);
    let legacy_slugs = variants
        .iter()
        .filter_map(|variant| variant.legacy_slug.clone())
        .collect();
    AvailableModel {
        name: model.id.clone(),
        default_on: true,
        supports_agent: Some(true),
        degradation_status: Some(0),
        tooltip_data: Some(tooltip.clone()),
        supports_thinking: Some(true),
        supports_images: Some(model.images),
        supports_max_mode: Some(false),
        client_display_name: Some(model.display_name.clone()),
        server_model_name: Some(model.id.clone()),
        supports_non_max_mode: Some(true),
        tooltip_data_for_max_mode: Some(tooltip.clone()),
        is_recommended_for_background_composer: Some(false),
        supports_plan_mode: Some(true),
        inputbox_short_model_name: Some(model.display_name.clone()),
        supports_sandboxing: Some(true),
        supports_cmd_k: Some(false),
        parameter_definitions: model_parameters(&axes),
        variants,
        legacy_slugs,
        named_model_section_index: Some(1),
        vendor_name: Some(model.provider_type.clone()),
        vendor: Some(AvailableModelVendor {
            id: 6,
            display_name: model.provider_type.clone(),
        }),
        model_picker_badges: vec![ModelPickerBadge {
            label: model.plugin_name.clone(),
            variant: 1,
            dismiss_on_selection: false,
        }],
    }
}

fn cli_local_model_credentials() -> agent::model_details::Credentials {
    agent::model_details::Credentials::ApiKeyCredentials(agent::ApiKeyCredentials {
        api_key: CLI_LOCAL_MODEL_API_KEY.into(),
        base_url: None,
    })
}

fn usable_plugin_model(model: &PluginModelDescriptor) -> agent::ModelDetails {
    agent::ModelDetails {
        model_id: model.id.clone(),
        display_model_id: model.id.clone(),
        display_name: model.display_name.clone(),
        display_name_short: model.display_name.clone(),
        thinking_details: Some(agent::ThinkingDetails::default()),
        credentials: Some(cli_local_model_credentials()),
        ..Default::default()
    }
}

fn usable_model(model: &ModelConfig) -> agent::ModelDetails {
    agent::ModelDetails {
        model_id: model.model_hash.clone(),
        display_model_id: model.model_hash.clone(),
        display_name: model.display_name.clone(),
        display_name_short: model.display_name.clone(),
        thinking_details: Some(agent::ThinkingDetails::default()),
        credentials: Some(cli_local_model_credentials()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelType, OPENAI_CHAT_ENDPOINT};

    fn model() -> ModelConfig {
        model_with(crate::model::PopupOptions::default())
    }

    fn model_with(popup_options: crate::model::PopupOptions) -> ModelConfig {
        ModelConfig {
            model_hash: "local-model-hash".into(),
            sort_order: 0,
            display_name: "Local Model".into(),
            group_name: None,
            model_type: ModelType::OpenAi,
            base_url: "https://provider.example/v1/chat/completions".into(),
            use_full_url: true,
            api_key: "provider-secret".into(),
            tooltip_data: "Local Model".into(),
            model_id: "upstream-model".into(),
            reasoning_effort: None,
            openai_endpoint: OPENAI_CHAT_ENDPOINT.into(),
            openai_extra_params_enabled: false,
            openai_extra_params: serde_json::json!({}),
            custom_headers_enabled: false,
            custom_headers: serde_json::json!({}),
            anthropic_extra_params_enabled: false,
            anthropic_extra_params: serde_json::json!({}),
            context_window_tokens: None,
            max_completion_tokens: None,
            anthropic_max_tokens: None,
            anthropic_thinking_effort: None,
            thinking_budget_tokens: None,
            popup_options,
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    #[test]
    fn cli_model_details_use_local_routing_credentials() {
        let details = usable_model(&model());
        assert_eq!(details.model_id, "local-model-hash");
        assert_eq!(details.display_name, "Local Model");
        let agent::model_details::Credentials::ApiKeyCredentials(credentials) =
            details.credentials.expect("API credentials")
        else {
            panic!("expected API key credentials");
        };
        assert_eq!(credentials.api_key, CLI_LOCAL_MODEL_API_KEY);
        assert_eq!(credentials.base_url, None);
        assert_ne!(credentials.api_key, "provider-secret");
    }

    #[test]
    fn cli_plugin_model_details_use_local_routing_credentials() {
        let details = usable_plugin_model(&PluginModelDescriptor {
            id: "plugin:test/provider/model".into(),
            plugin_id: "plugin:test".into(),
            plugin_name: "Test Plugin".into(),
            provider_id: "provider".into(),
            model_id: "model".into(),
            display_name: "Plugin Model".into(),
            description: None,
            icon: String::new(),
            provider_type: "test".into(),
            max_output_tokens: None,
            images: false,
            enabled: true,
        });
        assert_eq!(details.model_id, "plugin:test/provider/model");
        let agent::model_details::Credentials::ApiKeyCredentials(credentials) =
            details.credentials.expect("API credentials")
        else {
            panic!("expected API key credentials");
        };
        assert_eq!(credentials.api_key, CLI_LOCAL_MODEL_API_KEY);
        assert_eq!(credentials.base_url, None);
    }

    #[test]
    fn cli_default_responses_use_the_local_model_hash() {
        let models = vec![model()];
        let details = default_model_details(&models, &[]).expect("default model");
        assert_eq!(details.model_id, "local-model-hash");

        let response = default_model_response(&models, &[]);
        assert_eq!(response.model, "local-model-hash");
        assert_eq!(response.thinking_model, "local-model-hash");

        let nudge = default_model_nudge_response(&models, &[]);
        assert_eq!(
            nudge.models_with_no_default_switch,
            vec!["local-model-hash"]
        );
    }

    fn parameter_ids(model: &ModelConfig) -> Vec<&'static str> {
        model_axes(model).iter().map(|axis| axis.id).collect()
    }

    #[test]
    fn popup_publishes_only_the_axes_the_model_enables() {
        let options = crate::model::PopupOptions {
            context_enabled: false,
            effort_enabled: false,
            fast_enabled: false,
            temperature_enabled: false,
            max_output_tokens_enabled: false,
            reasoning_enabled: false,
            ..Default::default()
        };
        assert!(parameter_ids(&model_with(options)).is_empty());
    }

    #[test]
    fn openai_chat_effort_control_sends_a_real_reasoning_effort() {
        let options = crate::model::PopupOptions::default()
            .normalize(crate::model::ProviderType::OpenAiChat)
            .expect("valid options");
        let model = model_with(options);
        let axes = model_axes(&model);
        let effort = axes
            .iter()
            .find(|axis| axis.id == "reasoning")
            .expect("effort axis");
        assert!(effort.values.iter().any(|(value, _)| value == "xhigh"));
        // Chat Completions has no independent Reasoning switch.
        assert!(!parameter_ids(&model).contains(&"thinking"));
    }

    #[test]
    fn every_published_variant_uses_values_the_axis_offers() {
        let model = model();
        let axes = model_axes(&model);
        for variant in model_variants("hash", "Model", &model_tooltip(&model), &axes, true) {
            for parameter in &variant.parameter_values {
                let axis = axes
                    .iter()
                    .find(|axis| axis.id == parameter.id)
                    .unwrap_or_else(|| panic!("unknown axis {}", parameter.id));
                assert!(
                    axis.values
                        .iter()
                        .any(|(value, _)| value == &parameter.value),
                    "variant sends {}={} which the axis does not offer",
                    parameter.id,
                    parameter.value
                );
            }
        }
    }

    #[test]
    fn exactly_one_variant_is_the_default_selection() {
        let model = model();
        let axes = model_axes(&model);
        let variants = model_variants("hash", "Model", &model_tooltip(&model), &axes, true);
        let defaults = variants
            .iter()
            .filter(|variant| variant.is_default_non_max_config == Some(true))
            .count();
        assert_eq!(defaults, 1);
    }
}
