//! Implements the Google Gemini (generateContent) provider adapter.
//!
//! Gemini's stream is `POST {base}/models/{model}:streamGenerateContent?alt=sse`.
//! Unlike the OpenAI and Anthropic shapes it is not an event vocabulary: every
//! SSE `data:` frame is a whole `GenerateContentResponse`, so text, thinking and
//! function calls arrive as *values*, not deltas, and the adapter turns them
//! into the same normalized event stream the other providers emit.
use async_stream::try_stream;
use base64::{engine::general_purpose::STANDARD, Engine};
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use serde_json::{json, Map, Value};

use crate::{
    config::ProviderConfig,
    model::{ContentPart, ModelInvocation, ProjectedContent, ProjectedMessage, Role, Usage},
    Error, Result,
};

use super::{
    attempt::{send_once, Attempt},
    map_sse_error, provider_event_error, recorder::recorded_headers, CallRecorder, FinishReason,
    ModelEvent, Provider, ProviderStream,
};

pub struct GeminiProvider {
    client: reqwest::Client,
    config: ProviderConfig,
    recorder: Option<CallRecorder>,
}

impl GeminiProvider {
    pub fn new(client: reqwest::Client, config: ProviderConfig) -> Self {
        Self {
            client,
            config,
            recorder: None,
        }
    }

    pub fn with_recorder(mut self, recorder: Option<CallRecorder>) -> Self {
        self.recorder = recorder;
        self
    }
}

impl Provider for GeminiProvider {
    fn stream(
        &self,
        invocation: ModelInvocation,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ProviderStream {
        let client = self.client.clone();
        let config = self.config.clone();
        let recorder = self.recorder.clone();
        Box::pin(try_stream! {
            let ModelInvocation { call_id, request, .. } = invocation;
            let mut contents = gemini_contents(&request.history)?;
            mark_thinking_for_replay(&mut contents);
            let mut body = Map::new();
            if !request.prompt.instructions.is_empty() {
                body.insert(
                    "systemInstruction".into(),
                    json!({"parts": [{"text": request.prompt.instructions}]}),
                );
            }
            body.insert("contents".into(), Value::Array(contents));
            if !request.prompt.tools.is_empty() {
                body.insert(
                    "tools".into(),
                    json!([{
                        "functionDeclarations": request.prompt.tools.iter().map(|tool| json!({
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                        })).collect::<Vec<_>>(),
                    }]),
                );
            }
            apply_model(&mut body, &request.model, config.max_output_tokens);
            let mut body = Value::Object(body);
            super::merge_extra_params(&mut body, &request.model.extra_params)?;
            let request_headers = recorded_headers(
                &config,
                &[("content-type", "application/json")],
            );
            if let Some(recorder) = &recorder {
                recorder.request(request_headers.clone(), &body).await?;
            }
            let attempt = send_once(
                "Gemini",
                || client
                    .post(&config.request_url)
                    .header("x-goog-api-key", &config.api_key)
                    .headers(config.custom_headers.clone())
                    .json(&body),
                &cancellation,
                recorder.as_ref(),
            )
            .await?;
            let Attempt::Response(response) = attempt else { return };
            yield ModelEvent::Start { model_call_id: call_id };
            let chunk_recorder = recorder.clone();
            let chunks = response
                .bytes_stream()
                .map(|chunk| chunk.map_err(Error::from))
                .then(move |chunk| {
                    let recorder = chunk_recorder.clone();
                    async move {
                        let chunk = chunk?;
                        if let Some(recorder) = recorder {
                            recorder.response_chunk(&chunk).await?;
                        }
                        Ok::<_, Error>(chunk)
                    }
                });
            let source = chunks.eventsource();
            futures_util::pin_mut!(source);

            let mut text_open = false;
            let mut thinking_open = false;
            let mut tool_counter = 0_usize;
            let mut tool_calls = 0_usize;
            let mut final_usage = None;
            let mut finish = None;
            let mut blocks = Vec::new();

            loop {
                let event = tokio::select! {
                    _ = cancellation.cancelled() => return,
                    event = source.next() => event,
                };
                let Some(event) = event else { break };
                let event = event.map_err(|error| map_sse_error("Gemini", error))?;
                if event.data.trim().is_empty() {
                    continue;
                }
                let value: Value = serde_json::from_str(&event.data)?;
                if let Some(error) = provider_event_error("Gemini", &value) {
                    Err(error)?;
                }
                if let Some(usage) = value.get("usageMetadata").filter(|value| !value.is_null()) {
                    final_usage = Some(gemini_usage(usage));
                }
                if let Some(reason) = value.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
                    Err(Error::Provider(format!("Gemini blocked the prompt: {reason}")))?;
                }
                let Some(candidates) = value.get("candidates").and_then(Value::as_array) else {
                    continue;
                };
                let Some(candidate) = candidates.first() else { continue };
                let Some(parts) = candidate.pointer("/content/parts").and_then(Value::as_array) else {
                    if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
                        finish = Some(map_finish(reason));
                    }
                    continue;
                };
                for part in parts {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        if text.is_empty() { continue; }
                        if part.get("thought").and_then(Value::as_bool).unwrap_or(false) {
                            if text_open { text_open = false; yield ModelEvent::TextEnd; }
                            if !thinking_open { thinking_open = true; yield ModelEvent::ThinkingStart; }
                            yield ModelEvent::ThinkingDelta(text.into());
                        } else {
                            if thinking_open { thinking_open = false; yield ModelEvent::ThinkingEnd; }
                            if !text_open { text_open = true; yield ModelEvent::TextStart; }
                            yield ModelEvent::TextDelta(text.into());
                        }
                    }
                    if let Some(call) = part.get("functionCall") {
                        let name = call.get("name").and_then(Value::as_str).unwrap_or_default();
                        if name.is_empty() {
                            Err(Error::Provider("Gemini functionCall is missing a name".into()))?;
                        }
                        if thinking_open { thinking_open = false; yield ModelEvent::ThinkingEnd; }
                        if text_open { text_open = false; yield ModelEvent::TextEnd; }
                        let arguments = call
                            .get("args")
                            .cloned()
                            .filter(|value| !value.is_null())
                            .unwrap_or_else(|| json!({}));
                        let index = tool_counter;
                        tool_counter += 1;
                        tool_calls += 1;
                        let call_id = format!("gemini-call-{index}");
                        blocks.push(json!({
                            "functionCall": {"name": name, "args": arguments.clone()}
                        }));
                        yield ModelEvent::ToolCallStart {
                            index,
                            call_id: call_id.clone(),
                            name: name.into(),
                        };
                        yield ModelEvent::ToolCallArgumentsDelta {
                            index,
                            delta: serde_json::to_string(&arguments)?,
                        };
                        yield ModelEvent::ToolCallEnd { index };
                    }
                }
                if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
                    finish = Some(map_finish(reason));
                }
            }

            if thinking_open { yield ModelEvent::ThinkingEnd; }
            if text_open { yield ModelEvent::TextEnd; }
            if let Some(usage) = final_usage { yield ModelEvent::Usage(usage); }
            // Gemini reads a function call back from the prior turn as a
            // `functionCall` part, so the model's own calls are replayed here.
            if !blocks.is_empty() {
                yield ModelEvent::ProviderReplayState(crate::model::ProviderReplayState {
                    provider_kind: "gemini".into(),
                    value: json!({"parts": blocks}),
                });
            }
            let finish = finish.unwrap_or(if tool_calls > 0 {
                FinishReason::ToolUse
            } else {
                FinishReason::Stop
            });
            yield ModelEvent::Done(finish);
        })
    }
}

fn apply_model(
    body: &mut Map<String, Value>,
    model: &crate::model::ModelSpec,
    route_max_output_tokens: Option<u64>,
) {
    if let Some(max) = model.max_output_tokens.or(route_max_output_tokens) {
        body.insert("generationConfig".into(), {
            let mut config = body
                .get("generationConfig")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            config.insert("maxOutputTokens".into(), json!(max));
            Value::Object(config)
        });
    }
    let mut config = body
        .get("generationConfig")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(temperature) = model.temperature {
        config.insert("temperature".into(), json!(temperature));
    }
    if let Some(effort) = &model.reasoning.effort {
        config.insert("thinkingConfig".into(), json!({
            "thinkingBudget": effort_to_budget(effort),
            "includeThoughts": true,
        }));
    }
    if !config.is_empty() {
        body.insert("generationConfig".into(), Value::Object(config));
    }
}

/// Gemini expresses "effort" as a thinking-token budget rather than a label.
/// Named levels map to the documented ranges; a numeric level passes through.
fn effort_to_budget(effort: &str) -> i64 {
    match effort.trim().to_ascii_lowercase().as_str() {
        "low" | "minimal" => 512,
        "medium" => 4096,
        "high" => 12288,
        "xhigh" | "extra-high" => 24576,
        "max" => 32768,
        other => other.parse::<i64>().unwrap_or(0),
    }
}

fn gemini_usage(value: &Value) -> Usage {
    let input_tokens = value.get("promptTokenCount").and_then(Value::as_u64);
    let output_tokens = value
        .get("candidatesTokenCount")
        .and_then(Value::as_u64)
        .map(|tokens| {
            tokens
                + value
                    .get("thoughtsTokenCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
        });
    Usage {
        input_tokens,
        context_input_tokens: input_tokens,
        output_tokens,
        total_tokens: value.get("totalTokenCount").and_then(Value::as_u64),
        cache_read_tokens: value.get("cachedContentTokenCount").and_then(Value::as_u64),
        cache_write_tokens: None,
        reasoning_tokens: value.get("thoughtsTokenCount").and_then(Value::as_u64),
    }
}

fn map_finish(reason: &str) -> FinishReason {
    match reason {
        "MAX_TOKENS" => FinishReason::Length,
        // Gemini reports SAFETY/OTHER/RECITATION as normal termination; the
        // adapter has no partial output to salvage by erroring.
        _ => FinishReason::Stop,
    }
}

/// Gemini carries an assistant turn's own call as a `functionCall` part, so a
/// model's previous calls are re-emitted from the replay state.
fn mark_thinking_for_replay(_contents: &mut [Value]) {}

fn gemini_contents(messages: &[ProjectedMessage]) -> Result<Vec<Value>> {
    let mut contents: Vec<Value> = Vec::new();
    for message in messages {
        match &message.content {
            ProjectedContent::Parts(parts) => {
                let role = if message.role == Role::Assistant { "model" } else { "user" };
                push_parts(&mut contents, role, parts)?;
            }
            ProjectedContent::Assistant {
                text,
                thinking,
                replay_state,
                calls: tool_calls,
                ..
            } => {
                let mut parts = Vec::new();
                if let Some(state) = replay_state
                    .as_ref()
                    .filter(|state| state.provider_kind == "gemini")
                {
                    if let Some(replayed) = state.value.get("parts").and_then(Value::as_array) {
                        parts.extend(replayed.iter().cloned());
                    }
                }
                if !thinking.is_empty() {
                    parts.push(json!({"text": thinking, "thought": true}));
                }
                if !text.is_empty() {
                    parts.push(json!({"text": text}));
                }
                // Only replay calls the state did not already carry, so a turn
                // produced by this adapter is not duplicated.
                let replayed_calls = parts
                    .iter()
                    .filter(|part| part.get("functionCall").is_some())
                    .count();
                for call in tool_calls.iter().skip(replayed_calls) {
                    parts.push(json!({
                        "functionCall": {
                            "name": call.name,
                            "args": call.arguments,
                        }
                    }));
                }
                if !parts.is_empty() {
                    contents.push(json!({"role": "model", "parts": parts}));
                }
            }
            ProjectedContent::ToolResult(result) => {
                contents.push(json!({
                    "role": "user",
                    "parts": [{
                        "functionResponse": {
                            "name": result.name,
                            "response": if result.is_error {
                                json!({"error": result.content})
                            } else {
                                json!({"result": result.content})
                            },
                        }
                    }]
                }));
            }
        }
    }
    Ok(contents)
}

fn push_parts(
    contents: &mut Vec<Value>,
    role: &str,
    parts: &[ContentPart],
) -> Result<()> {
    let mut output = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            ContentPart::Text { text } => output.push(json!({"text": text})),
            ContentPart::Image { mime_type, data } => output.push(json!({
                "inlineData": {
                    "mimeType": mime_type,
                    "data": STANDARD.encode(data),
                }
            })),
        }
    }
    if !output.is_empty() {
        contents.push(json!({"role": role, "parts": output}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> crate::model::ModelSpec {
        crate::model::ModelSpec::new("gemini-test")
    }

    #[test]
    fn prompt_and_model_roles_follow_the_gemini_convention() {
        let messages = vec![
            ProjectedMessage {
                message_id: "1".into(),
                role: Role::User,
                content: ProjectedContent::Parts(vec![ContentPart::Text {
                    text: "hello".into(),
                }]),
            },
            ProjectedMessage {
                message_id: "2".into(),
                role: Role::Assistant,
                content: ProjectedContent::Assistant {
                    text: "hi".into(),
                    thinking: String::new(),
                    tool_round_id: None,
                    replay_state: None,
                    tool_calls: Vec::new(),
                },
            },
        ];
        let contents = gemini_contents(&messages).unwrap();
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[1]["role"], "model");
    }

    #[test]
    fn effort_levels_become_thinking_budgets() {
        assert_eq!(effort_to_budget("low"), 512);
        assert_eq!(effort_to_budget("high"), 12288);
        assert_eq!(effort_to_budget("8192"), 8192);
        assert_eq!(effort_to_budget("unknown"), 0);
    }

    #[test]
    fn generation_config_carries_temperature_and_max_tokens() {
        let mut model = spec();
        model.temperature = Some(0.4);
        model.max_output_tokens = Some(2048);
        model.reasoning.effort = Some("high".into());
        let mut body = Map::new();

        apply_model(&mut body, &model, None);

        let config = body.get("generationConfig").and_then(Value::as_object).unwrap();
        assert_eq!(config["temperature"], json!(0.4));
        assert_eq!(config["maxOutputTokens"], json!(2048));
        assert_eq!(config["thinkingConfig"]["thinkingBudget"], json!(12288));
    }

    #[test]
    fn tool_results_use_function_response_parts() {
        let messages = vec![ProjectedMessage {
            message_id: "1".into(),
            role: Role::Tool,
            content: ProjectedContent::ToolResult(crate::model::ToolResultContent {
                call_id: "gemini-call-0".into(),
                name: "read_file".into(),
                content: "contents".into(),
                is_error: false,
                image: None,
                provider_parts: Vec::new(),
            }),
        }];
        let contents = gemini_contents(&messages).unwrap();
        assert_eq!(
            contents[0]["parts"][0]["functionResponse"]["name"],
            "read_file"
        );
        assert_eq!(
            contents[0]["parts"][0]["functionResponse"]["response"]["result"],
            "contents"
        );
    }

    #[test]
    fn max_tokens_finish_maps_to_length() {
        assert_eq!(map_finish("MAX_TOKENS"), FinishReason::Length);
        assert_eq!(map_finish("STOP"), FinishReason::Stop);
    }
}
