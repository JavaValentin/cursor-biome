//! Hand-written protobuf types for Cursor's `Inference` transport.
//!
//! Field numbering is taken from the protobuf descriptors embedded in the
//! installed Cursor build, so these match the client exactly. Only the fields
//! this gateway reads or writes are declared; unknown fields are skipped by
//! prost, which keeps the adapter tolerant of newer Cursor builds.
//!
//! Two related services speak these messages:
//!
//! * `aiserver.v1.InferenceService/Stream` - server streaming, request is an
//!   [`InferenceStreamRequest`], response stream is [`InferenceStreamResponse`].
//! * `aiserver.v1.InferenceService/RunInference` (+ its `RunInferenceSSE` and
//!   `RunInferencePoll` companions) - bidi, request stream is
//!   [`RunInferenceClientMessage`], response stream is
//!   [`RunInferenceServerMessage`]. Over HTTP/1 Cursor opens the stream with
//!   `RunInferenceSSE` and pushes each client message through `BidiAppend`
//!   wrapped in this same message type.
//!
//! The response payload of invocation frames is an [`InferenceStreamResponse`]
//! in both cases, so one converter serves both transports.

use prost_types::Struct;

/// Client -> server: request one model invocation on an open run.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceInvokeModel {
    #[prost(string, tag = "1")]
    pub invocation_id: String,
    #[prost(message, optional, tag = "2")]
    pub request: Option<InferenceStreamRequest>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceStreamRequest {
    #[prost(message, repeated, tag = "1")]
    pub messages: Vec<InferenceCoreMessage>,
    #[prost(message, repeated, tag = "2")]
    pub tools: Vec<InferenceAgentTool>,
    #[prost(message, optional, tag = "4")]
    pub model_config: Option<InferenceModelConfig>,
    #[prost(string, optional, tag = "5")]
    pub model_id: Option<String>,
    #[prost(string, optional, tag = "6")]
    pub invocation_id: Option<String>,
    #[prost(message, optional, tag = "7")]
    pub requested_model: Option<InferenceRequestedModel>,
    #[prost(string, optional, tag = "8")]
    pub conversation_id: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceModelConfig {
    #[prost(int32, optional, tag = "1")]
    pub max_tokens: Option<i32>,
    #[prost(float, optional, tag = "2")]
    pub temperature: Option<f32>,
    #[prost(float, optional, tag = "3")]
    pub top_p: Option<f32>,
    #[prost(string, repeated, tag = "4")]
    pub stop_sequences: Vec<String>,
    #[prost(int32, optional, tag = "5")]
    pub top_k: Option<i32>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceCoreMessage {
    #[prost(enumeration = "InferenceMessageRole", tag = "1")]
    pub role: i32,
    #[prost(message, repeated, tag = "4")]
    pub tool_calls: Vec<InferenceToolCall>,
    #[prost(message, repeated, tag = "7")]
    pub reasoning_parts: Vec<InferenceReasoningPart>,
    #[prost(oneof = "inference_core_message::Content", tags = "2, 3, 6")]
    pub content: Option<inference_core_message::Content>,
}

pub mod inference_core_message {
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Content {
        #[prost(string, tag = "2")]
        Text(String),
        #[prost(message, tag = "3")]
        Parts(super::InferenceContentParts),
        #[prost(message, tag = "6")]
        ToolContent(super::InferenceToolResultContent),
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceContentParts {
    #[prost(message, repeated, tag = "1")]
    pub parts: Vec<InferenceContentPart>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceContentPart {
    #[prost(oneof = "inference_content_part::Part", tags = "1, 2, 3")]
    pub part: Option<inference_content_part::Part>,
}

pub mod inference_content_part {
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Part {
        #[prost(message, tag = "1")]
        Text(super::InferenceTextPart),
        #[prost(message, tag = "2")]
        Image(super::InferenceImagePart),
        #[prost(message, tag = "3")]
        File(super::InferenceFilePart),
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceTextPart {
    #[prost(string, tag = "1")]
    pub text: String,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceImagePart {
    #[prost(string, tag = "1")]
    pub data: String,
    #[prost(string, tag = "2")]
    pub mime_type: String,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceFilePart {
    #[prost(string, tag = "1")]
    pub data: String,
    #[prost(string, tag = "2")]
    pub media_type: String,
    #[prost(string, optional, tag = "3")]
    pub filename: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceToolCall {
    #[prost(string, tag = "1")]
    pub tool_call_id: String,
    #[prost(string, tag = "2")]
    pub tool_name: String,
    #[prost(message, optional, tag = "3")]
    pub args: Option<Struct>,
    #[prost(string, optional, tag = "4")]
    pub raw_tool_call_args: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceReasoningPart {
    #[prost(bool, tag = "1")]
    pub is_redacted: bool,
    #[prost(string, tag = "2")]
    pub text: String,
    #[prost(string, optional, tag = "3")]
    pub signature: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceToolResultContent {
    #[prost(message, repeated, tag = "1")]
    pub parts: Vec<InferenceToolResultPart>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceToolResultPart {
    #[prost(string, tag = "1")]
    pub tool_call_id: String,
    #[prost(string, tag = "2")]
    pub tool_name: String,
    #[prost(message, optional, tag = "3")]
    pub result: Option<prost_types::Value>,
    #[prost(bool, tag = "4")]
    pub is_error: bool,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceAgentTool {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub description: String,
    #[prost(message, optional, tag = "3")]
    pub parameters: Option<Struct>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceRequestedModel {
    #[prost(string, tag = "1")]
    pub model_id: String,
    #[prost(bool, tag = "2")]
    pub max_mode: bool,
    #[prost(message, repeated, tag = "3")]
    pub parameters: Vec<InferenceModelParameterValue>,
    #[prost(bool, tag = "4")]
    pub built_in_model: bool,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceModelParameterValue {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub value: String,
}

/// Server -> client: one frame on the run stream.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceServerMessage {
    #[prost(
        oneof = "run_inference_server_message::Message",
        tags = "1, 2, 3, 4, 5"
    )]
    pub message: Option<run_inference_server_message::Message>,
    #[prost(uint64, tag = "100")]
    pub seq: u64,
}

pub mod run_inference_server_message {
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Message {
        #[prost(message, tag = "1")]
        Heartbeat(super::RunInferenceHeartbeat),
        #[prost(message, tag = "2")]
        RunReady(super::RunInferenceRunReady),
        #[prost(message, tag = "3")]
        InvocationResponse(super::RunInferenceInvocationResponse),
        #[prost(message, tag = "4")]
        InvocationEnd(super::RunInferenceInvocationEnd),
        #[prost(message, tag = "5")]
        SubagentModelsResolved(super::RunInferenceSubagentModelsResolved),
    }
}

#[derive(Clone, Copy, PartialEq, ::prost::Message)]
pub struct RunInferenceHeartbeat {
    #[prost(bool, tag = "1")]
    pub accepts_speculative_invocations: bool,
    #[prost(bool, tag = "2")]
    pub accepts_compressed_speculative_invocations: bool,
    #[prost(uint64, tag = "3")]
    pub client_seq_acked: u64,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceSubagentModelsResolved {
    #[prost(string, tag = "1")]
    pub resolution_id: String,
    #[prost(message, repeated, tag = "2")]
    pub models: Vec<RunInferenceResolvedSubagentModel>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceResolvedSubagentModel {
    #[prost(string, tag = "1")]
    pub requested: String,
    #[prost(string, optional, tag = "2")]
    pub resolved: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceRunReady {
    #[prost(message, optional, tag = "1")]
    pub resolved_model: Option<InferenceRequestedModel>,
    #[prost(bool, tag = "2")]
    pub supports_self_summary: bool,
    #[prost(string, optional, tag = "3")]
    pub routed_model_display_name: Option<String>,
    /// Required by Cursor's local loop: without it the client refuses the run
    /// with "The server sent no prompt metadata for <model>".
    #[prost(message, optional, tag = "4")]
    pub prompt_model_metadata: Option<RunInferencePromptModelMetadata>,
    #[prost(bool, tag = "7")]
    pub accepts_client_heartbeat: bool,
    #[prost(bool, tag = "8")]
    pub accepts_agent_events: bool,
    #[prost(bool, tag = "13")]
    pub accepts_aborted_finish: bool,
    #[prost(bool, tag = "15")]
    pub accepts_tool_call_events: bool,
}

/// Tells Cursor's local loop which prompt family to build for this model.
///
/// The client only accepts a `vendor` it knows and a published
/// `prompt_version`; anything else and it treats the model as unclassified and
/// refuses to run. Both are plain strings on the wire.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferencePromptModelMetadata {
    #[prost(string, tag = "1")]
    pub vendor: String,
    #[prost(string, tag = "2")]
    pub prompt_version: String,
    #[prost(bool, tag = "3")]
    pub is_sonnet45: bool,
    #[prost(bool, tag = "4")]
    pub is_gemini3: bool,
    #[prost(bool, tag = "5")]
    pub is_gpt51: bool,
    #[prost(bool, tag = "7")]
    pub is_gpt5: bool,
    #[prost(bool, tag = "16")]
    pub is_claude_4x: bool,
    #[prost(bool, tag = "23")]
    pub is_gpt5_family: bool,
    #[prost(string, optional, tag = "30")]
    pub reasoning_effort: Option<String>,
    #[prost(int32, optional, tag = "32")]
    pub agent_token_limit: Option<i32>,
    #[prost(int32, optional, tag = "33")]
    pub estimated_cache_ttl_ms: Option<i32>,
    /// Cursor's local loop builds its toolset from these; an empty map is what
    /// hides Goals, subagents and the other capability-gated tools.
    #[prost(map = "string, message", tag = "36")]
    pub feature_flags: std::collections::HashMap<String, prost_types::Value>,
    /// One row per agent mode. Cursor fails any turn whose mode has no row here,
    /// so omitting this makes every mode but Agent impossible.
    #[prost(message, repeated, tag = "46")]
    pub agent_mode_configs: Vec<RunInferenceAgentModeConfig>,
    #[prost(bool, tag = "47")]
    pub use_new_plan_mode_prompts: bool,
    #[prost(string, optional, tag = "39")]
    pub effort_level: Option<String>,
    #[prost(bool, tag = "40")]
    pub supports_assistant_message_prefill: bool,
    #[prost(bool, tag = "41")]
    pub enable_line_numbers: bool,
    #[prost(bool, tag = "42")]
    pub use_sparse_read_line_numbers: bool,
    #[prost(string, tag = "44")]
    pub self_identity_name: String,
    #[prost(bool, optional, tag = "52")]
    pub enable_semantic_search: Option<bool>,
}

/// One `agent_mode_configs` row: the mode and its behaviour.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceAgentModeConfig {
    #[prost(string, tag = "1")]
    pub mode_id: String,
    #[prost(bool, tag = "2")]
    pub enable_ask_question_tool: bool,
    #[prost(message, optional, tag = "3")]
    pub switch_mode_tool_config: Option<RunInferenceSwitchModeToolConfig>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceSwitchModeToolConfig {
    #[prost(string, repeated, tag = "1")]
    pub target_modes: Vec<String>,
}

/// The mode ids Cursor's client maps to its own `AgentMode` enum. A row for a
/// id it does not know is ignored; a mode with no row fails the turn.
pub const AGENT_MODE_IDS: [&str; 6] = ["agent", "chat", "plan", "debug", "triage", "multitask"];

/// Every mode, each able to switch to the others and to ask the user questions.
///
/// `switch_mode_tool_config` is what lets the agent move between modes mid-run
/// (Agent to Plan, Plan to Agent, and so on); without it the mode is fixed for
/// the turn.
pub fn default_agent_mode_configs() -> Vec<RunInferenceAgentModeConfig> {
    AGENT_MODE_IDS
        .iter()
        .map(|mode| RunInferenceAgentModeConfig {
            mode_id: (*mode).to_string(),
            enable_ask_question_tool: true,
            switch_mode_tool_config: Some(RunInferenceSwitchModeToolConfig {
                target_modes: AGENT_MODE_IDS
                    .iter()
                    .filter(|target| *target != mode)
                    .map(|target| (*target).to_string())
                    .collect(),
            }),
        })
        .collect()
}

/// Vendors Cursor's local loop accepts in prompt metadata.
pub const KNOWN_VENDORS: [&str; 7] = [
    "anthropic",
    "openai",
    "google",
    "xai",
    "zai",
    "cursor",
    "unknown",
];

/// Prompt families this Cursor build can build. `latest` is the generic one.
pub const KNOWN_PROMPT_VERSIONS: [&str; 7] = [
    "dsv3-1018",
    "dsv3-1205",
    "cursor-0226",
    "latest",
    "gpt5-codex",
    "codex-cloud",
    "haiku",
];

impl RunInferencePromptModelMetadata {
    /// Builds metadata from the model that will actually answer.
    ///
    /// The vendor follows the provider, and the prompt version falls back to
    /// `latest` unless the model name maps to a family Cursor knows. Erring
    /// toward `latest` keeps an unrecognized model working instead of making
    /// Cursor reject the turn outright.
    pub fn for_model(
        model_id: &str,
        display_name: Option<&str>,
        reasoning_effort: Option<&str>,
    ) -> Self {
        let name = format!(
            "{} {}",
            model_id.to_ascii_lowercase(),
            display_name.unwrap_or("").to_ascii_lowercase()
        );
        let vendor = if name.contains("claude") || name.contains("anthropic") {
            "anthropic"
        } else if name.contains("gemini") || name.contains("google") {
            "google"
        } else if name.contains("grok") || name.contains("xai") {
            "xai"
        } else if name.contains("gpt")
            || name.contains("codex")
            || name.contains("o1")
            || name.contains("o3")
            || name.contains("o4")
        {
            "openai"
        } else {
            // An unknown family still needs a valid enum value; `unknown` is
            // the value Cursor documents for exactly this case.
            "unknown"
        };
        let is_claude = vendor == "anthropic";
        let is_gemini = vendor == "google";
        let is_openai = vendor == "openai";
        let prompt_version = if is_openai && name.contains("codex") {
            "gpt5-codex"
        } else if is_claude && name.contains("haiku") {
            "haiku"
        } else {
            "latest"
        };
        let effort = reasoning_effort.unwrap_or("").trim().to_string();
        Self {
            vendor: vendor.into(),
            prompt_version: prompt_version.into(),
            // Only claim the specific families the model name actually matches;
            // a wrong flag changes which prompt Cursor builds.
            is_sonnet45: name.contains("sonnet") && name.contains("4.5"),
            is_gemini3: is_gemini && name.contains("3"),
            is_gpt51: is_openai && name.contains("gpt-5.1"),
            is_gpt5: is_openai && name.contains("gpt-5"),
            is_claude_4x: is_claude
                && (name.contains("claude-4") || name.contains("opus") || name.contains("sonnet")),
            is_gpt5_family: is_openai && name.contains("gpt-5"),
            reasoning_effort: (!effort.is_empty()).then(|| effort.clone()),
            agent_token_limit: None,
            estimated_cache_ttl_ms: None,
            feature_flags: std::collections::HashMap::new(),
            agent_mode_configs: default_agent_mode_configs(),
            use_new_plan_mode_prompts: true,
            effort_level: (!effort.is_empty()).then_some(effort),
            self_identity_name: display_name.unwrap_or(model_id).to_string(),
            supports_assistant_message_prefill: false,
            enable_line_numbers: false,
            use_sparse_read_line_numbers: false,
            enable_semantic_search: None,
        }
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceInvocationResponse {
    #[prost(string, tag = "1")]
    pub invocation_id: String,
    #[prost(message, optional, tag = "2")]
    pub response: Option<InferenceStreamResponse>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceStreamResponse {
    #[prost(
        oneof = "inference_stream_response::Response",
        tags = "1, 2, 3, 4, 5, 8, 9, 7"
    )]
    pub response: Option<inference_stream_response::Response>,
}

pub mod inference_stream_response {
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Response {
        #[prost(message, tag = "1")]
        TextPart(super::InferenceTextStreamPart),
        #[prost(message, tag = "2")]
        ToolCallPart(super::InferenceToolCallStreamPart),
        #[prost(message, tag = "3")]
        Usage(super::InferenceUsageInfo),
        #[prost(message, tag = "4")]
        ResponseInfo(super::InferenceResponseInfo),
        #[prost(message, tag = "5")]
        ExtendedUsage(super::InferenceExtendedUsageInfo),
        #[prost(message, tag = "8")]
        Error(super::InferenceStreamError),
        #[prost(message, tag = "9")]
        ThinkingPart(super::InferenceThinkingStreamPart),
        #[prost(message, tag = "7")]
        InvocationId(super::InferenceInvocationIdInfo),
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceTextStreamPart {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(bool, tag = "2")]
    pub is_final: bool,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceThinkingStreamPart {
    #[prost(string, tag = "1")]
    pub text: String,
    #[prost(string, optional, tag = "2")]
    pub signature: Option<String>,
    #[prost(bool, tag = "3")]
    pub is_final: bool,
    #[prost(bool, tag = "4")]
    pub is_already_summarized: bool,
    #[prost(string, optional, tag = "5")]
    pub model_name: Option<String>,
    #[prost(string, optional, tag = "6")]
    pub redacted_data: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceToolCallStreamPart {
    #[prost(string, tag = "1")]
    pub tool_call_id: String,
    #[prost(string, tag = "2")]
    pub tool_name: String,
    #[prost(string, tag = "3")]
    pub args: String,
    #[prost(bool, tag = "4")]
    pub is_complete: bool,
    #[prost(int32, optional, tag = "5")]
    pub tool_index: Option<i32>,
}

#[derive(Clone, Copy, PartialEq, ::prost::Message)]
pub struct InferenceUsageInfo {
    #[prost(int32, tag = "1")]
    pub prompt_tokens: i32,
    #[prost(int32, tag = "2")]
    pub completion_tokens: i32,
    #[prost(int32, optional, tag = "3")]
    pub total_tokens: Option<i32>,
}

#[derive(Clone, Copy, PartialEq, ::prost::Message)]
pub struct InferenceExtendedUsageInfo {
    #[prost(int32, tag = "1")]
    pub input_tokens: i32,
    #[prost(int32, tag = "2")]
    pub output_tokens: i32,
    #[prost(int32, tag = "3")]
    pub cache_read_tokens: i32,
    #[prost(int32, tag = "4")]
    pub cache_write_tokens: i32,
    #[prost(int32, tag = "5")]
    pub max_tokens: i32,
    #[prost(int32, tag = "6")]
    pub reasoning_tokens: i32,
    #[prost(int32, tag = "7")]
    pub context_input_tokens: i32,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceResponseInfo {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub model: String,
    #[prost(int64, tag = "3")]
    pub created_at: i64,
    #[prost(message, repeated, tag = "4")]
    pub messages: Vec<InferenceResponseMessage>,
    #[prost(string, optional, tag = "5")]
    pub error_message: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceResponseMessage {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(enumeration = "InferenceMessageRole", tag = "2")]
    pub role: i32,
    #[prost(string, optional, tag = "3")]
    pub content: Option<String>,
    #[prost(message, repeated, tag = "4")]
    pub tool_calls: Vec<InferenceToolCall>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceInvocationIdInfo {
    #[prost(string, tag = "1")]
    pub invocation_id: String,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InferenceStreamError {
    #[prost(string, tag = "1")]
    pub message: String,
    #[prost(string, tag = "2")]
    pub code: String,
    #[prost(bool, tag = "3")]
    pub is_input_token_limit_error: bool,
    #[prost(bool, tag = "4")]
    pub is_output_token_limit_error: bool,
    #[prost(enumeration = "InferenceStreamErrorType", tag = "5")]
    pub error_type: i32,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceInvocationEnd {
    #[prost(string, tag = "1")]
    pub invocation_id: String,
    #[prost(message, optional, tag = "2")]
    pub error: Option<RunInferenceInvocationError>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceInvocationError {
    #[prost(int32, tag = "1")]
    pub code: i32,
    #[prost(string, tag = "2")]
    pub message: String,
}

/// Client -> server: the outer frame on the RunInference stream.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceClientMessage {
    #[prost(
        oneof = "run_inference_client_message::Message",
        tags = "1, 2, 3, 4, 5, 6, 12"
    )]
    pub message: Option<run_inference_client_message::Message>,
    #[prost(uint64, tag = "100")]
    pub append_seq: u64,
}

pub mod run_inference_client_message {
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Message {
        #[prost(message, tag = "1")]
        RunRequest(::prost::alloc::boxed::Box<super::RunInferenceRunRequest>),
        #[prost(message, tag = "2")]
        InvokeModel(::prost::alloc::boxed::Box<super::RunInferenceInvokeModel>),
        #[prost(message, tag = "3")]
        CancelInvocation(super::RunInferenceCancelInvocation),
        #[prost(message, tag = "4")]
        FinishRun(super::RunInferenceFinishRun),
        #[prost(message, tag = "5")]
        ClientHeartbeat(super::RunInferenceClientHeartbeat),
        #[prost(message, tag = "6")]
        AgentEvent(super::RunInferenceAgentEvent),
        #[prost(message, tag = "12")]
        Resume(super::RunInferenceResume),
    }
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceCancelInvocation {
    #[prost(string, tag = "1")]
    pub invocation_id: String,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceFinishRun {
    #[prost(bool, tag = "1")]
    pub aborted: bool,
    #[prost(bool, optional, tag = "2")]
    pub turn_completed: Option<bool>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceAgentEvent {
    #[prost(string, tag = "1")]
    pub method_name: String,
    #[prost(string, tag = "2")]
    pub options_json: String,
    #[prost(int64, tag = "3")]
    pub client_reported_at_ms: i64,
}

#[derive(Clone, Copy, PartialEq, ::prost::Message)]
pub struct RunInferenceClientHeartbeat {}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceResume {
    #[prost(bytes = "vec", tag = "1")]
    pub resume_token: Vec<u8>,
    #[prost(uint64, tag = "2")]
    pub last_server_seq: u64,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceRunRequest {
    #[prost(string, tag = "1")]
    pub conversation_id: String,
    #[prost(string, optional, tag = "2")]
    pub conversation_group_id: Option<String>,
    #[prost(message, optional, tag = "3")]
    pub requested_model: Option<InferenceRequestedModel>,
    #[prost(message, repeated, tag = "4")]
    pub routing_conversation: Vec<RunInferenceRoutingMessage>,
    #[prost(string, optional, tag = "5")]
    pub agent_mode: Option<String>,
    #[prost(string, optional, tag = "6")]
    pub subagent_type_name: Option<String>,
    #[prost(string, optional, tag = "12")]
    pub previous_request_id: Option<String>,
    #[prost(string, optional, tag = "16")]
    pub turn_agent_mode: Option<String>,
    #[prost(bool, tag = "17")]
    pub supports_agent_loop_error: bool,
    #[prost(bool, tag = "18")]
    pub supports_delta_invocations: bool,
    #[prost(bool, tag = "20")]
    pub speculative_invocations: bool,
    #[prost(bool, tag = "21")]
    pub sends_client_first_call_timings: bool,
    #[prost(bool, tag = "22")]
    pub prewarm: bool,
    #[prost(string, optional, tag = "28")]
    pub prompt_cache_key: Option<String>,
}

#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInferenceRoutingMessage {
    #[prost(enumeration = "InferenceMessageRole", tag = "1")]
    pub role: i32,
    #[prost(string, tag = "2")]
    pub text: String,
}

/// Roles as Cursor numbers them on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum InferenceMessageRole {
    Unspecified = 0,
    User = 1,
    Assistant = 2,
    Tool = 3,
    System = 4,
}

/// Error classes Cursor uses to decide whether a failure is a token-limit
/// condition worth compacting over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum InferenceStreamErrorType {
    Unspecified = 0,
    Unknown = 1,
    InputTokenLimit = 2,
    OutputTokenLimit = 3,
    RateLimit = 4,
    Authentication = 5,
    Permission = 6,
    Overloaded = 7,
    ContentFilter = 8,
}

impl InferenceStreamError {
    /// Classifies a provider failure so Cursor can react to it (compact on a
    /// context overflow, retry on a rate limit) instead of showing a raw error.
    pub fn classify(message: impl Into<String>) -> Self {
        let message = message.into();
        let lower = message.to_ascii_lowercase();
        let (error_type, code) = if lower.contains("context length")
            || lower.contains("context_length")
            || lower.contains("too many tokens")
            || lower.contains("maximum context")
            || lower.contains("prompt is too long")
        {
            (
                InferenceStreamErrorType::InputTokenLimit,
                "input_token_limit",
            )
        } else if lower.contains("max_tokens") || lower.contains("output token limit") {
            (
                InferenceStreamErrorType::OutputTokenLimit,
                "output_token_limit",
            )
        } else if lower.contains("rate limit")
            || lower.contains("429")
            || lower.contains("too many requests")
        {
            (InferenceStreamErrorType::RateLimit, "rate_limit")
        } else if lower.contains("401")
            || lower.contains("unauthor")
            || lower.contains("invalid api key")
            || lower.contains("authentication")
        {
            (InferenceStreamErrorType::Authentication, "authentication")
        } else if lower.contains("403") || lower.contains("permission") {
            (InferenceStreamErrorType::Permission, "permission")
        } else if lower.contains("overloaded") || lower.contains("503") {
            (InferenceStreamErrorType::Overloaded, "overloaded")
        } else if lower.contains("content filter") || lower.contains("safety") {
            (InferenceStreamErrorType::ContentFilter, "content_filter")
        } else {
            (InferenceStreamErrorType::Unknown, "unknown")
        };
        Self {
            message,
            code: code.into(),
            is_input_token_limit_error: error_type == InferenceStreamErrorType::InputTokenLimit,
            is_output_token_limit_error: error_type == InferenceStreamErrorType::OutputTokenLimit,
            error_type: error_type as i32,
        }
    }
}

#[cfg(test)]
mod tests {
    use prost::Message;

    use super::*;

    #[test]
    fn text_stream_parts_round_trip_with_cursor_field_numbers() {
        let response = InferenceStreamResponse {
            response: Some(inference_stream_response::Response::TextPart(
                InferenceTextStreamPart {
                    text: "hello".into(),
                    is_final: false,
                },
            )),
        };
        let bytes = response.encode_to_vec();
        // field 1 (text_part), wire type 2 -> 0x0a
        assert_eq!(bytes[0], 0x0a);
        let decoded = InferenceStreamResponse::decode(bytes.as_slice()).unwrap();
        assert_eq!(decoded, response);
    }

    #[test]
    fn usage_and_thinking_parts_use_their_documented_tags() {
        let usage = InferenceStreamResponse {
            response: Some(inference_stream_response::Response::Usage(
                InferenceUsageInfo {
                    prompt_tokens: 10,
                    completion_tokens: 4,
                    total_tokens: Some(14),
                },
            )),
        };
        assert_eq!(usage.encode_to_vec()[0], 0x1a);

        let thinking = InferenceStreamResponse {
            response: Some(inference_stream_response::Response::ThinkingPart(
                InferenceThinkingStreamPart {
                    text: "why".into(),
                    signature: None,
                    is_final: false,
                    is_already_summarized: false,
                    model_name: None,
                    redacted_data: None,
                },
            )),
        };
        assert_eq!(thinking.encode_to_vec()[0], 0x4a);
    }

    /// Cursor's local loop rejects a run whose prompt metadata names a vendor or
    /// prompt version it does not know. Both lists are fixed in the client, so
    /// every model must map into them.
    #[test]
    fn prompt_metadata_only_uses_values_cursor_accepts() {
        let cases = [
            ("claude-sonnet-4-5", Some("Claude Sonnet 4.5")),
            ("claude-haiku-4", Some("Haiku")),
            ("gpt-5.1-codex", Some("GPT-5.1 Codex")),
            ("gpt-5", Some("GPT-5")),
            ("gemini-3-pro", Some("Gemini 3 Pro")),
            ("grok-4.5", Some("Grok 4.5")),
            (
                "deepseek/deepseek-v4.1-flash-1017-free",
                Some("DeepSeek V4.1 Flash"),
            ),
            ("", None),
        ];
        for (model_id, name) in cases {
            let metadata = RunInferencePromptModelMetadata::for_model(model_id, name, Some("high"));
            assert!(
                KNOWN_VENDORS.contains(&metadata.vendor.as_str()),
                "{model_id} produced unknown vendor {}",
                metadata.vendor
            );
            assert!(
                KNOWN_PROMPT_VERSIONS.contains(&metadata.prompt_version.as_str()),
                "{model_id} produced unknown prompt version {}",
                metadata.prompt_version
            );
            assert_eq!(metadata.self_identity_name, name.unwrap_or(model_id));
        }
    }

    /// Cursor fails a turn whose mode has no row in `agent_mode_configs`, and its
    /// own fallback only rescues Agent mode. Every mode it can send must be
    /// answered, or Ask/Plan/Debug/Triage/Multitask fail outright.
    #[test]
    fn every_agent_mode_has_a_row() {
        let configs = default_agent_mode_configs();
        for mode in AGENT_MODE_IDS {
            assert!(
                configs.iter().any(|config| config.mode_id == mode),
                "missing agent_mode_configs row for {mode}"
            );
        }
        let metadata = RunInferencePromptModelMetadata::for_model("claude-opus-5", None, None);
        assert_eq!(metadata.agent_mode_configs.len(), AGENT_MODE_IDS.len());
    }

    #[test]
    fn modes_can_switch_to_each_other_but_not_themselves() {
        let configs = default_agent_mode_configs();
        let plan = configs
            .iter()
            .find(|config| config.mode_id == "plan")
            .expect("plan row");
        let switch = plan
            .switch_mode_tool_config
            .as_ref()
            .expect("switch config");
        assert!(switch.target_modes.contains(&"agent".to_string()));
        assert!(!switch.target_modes.contains(&"plan".to_string()));
    }

    #[test]
    fn prompt_metadata_maps_families_to_the_right_vendor() {
        let claude = RunInferencePromptModelMetadata::for_model("claude-opus-5", None, None);
        assert_eq!(claude.vendor, "anthropic");
        assert!(claude.is_claude_4x);
        assert!(!claude.is_gpt5_family);

        let codex = RunInferencePromptModelMetadata::for_model("gpt-5.1-codex", None, Some("low"));
        assert_eq!(codex.vendor, "openai");
        assert_eq!(codex.prompt_version, "gpt5-codex");
        assert!(codex.is_gpt5_family);
        assert_eq!(codex.reasoning_effort.as_deref(), Some("low"));

        let gemini = RunInferencePromptModelMetadata::for_model("gemini-3-pro", None, None);
        assert_eq!(gemini.vendor, "google");
        assert!(gemini.is_gemini3);

        // An unrecognized model still yields a value Cursor will accept.
        let other = RunInferencePromptModelMetadata::for_model("some-local-model", None, None);
        assert_eq!(other.vendor, "unknown");
        assert_eq!(other.prompt_version, "latest");
    }

    #[test]
    fn roles_match_cursor_enumeration() {
        assert_eq!(InferenceMessageRole::User as i32, 1);
        assert_eq!(InferenceMessageRole::Assistant as i32, 2);
        assert_eq!(InferenceMessageRole::Tool as i32, 3);
        assert_eq!(InferenceMessageRole::System as i32, 4);
    }

    #[test]
    fn token_limit_failures_are_classified_for_cursor_compaction() {
        let error = InferenceStreamError::classify(
            "provider error: this model's maximum context length is 128000 tokens",
        );
        assert!(error.is_input_token_limit_error);
        assert_eq!(
            error.error_type,
            InferenceStreamErrorType::InputTokenLimit as i32
        );

        let rate = InferenceStreamError::classify("OpenAI Chat 429 Too Many Requests");
        assert_eq!(rate.error_type, InferenceStreamErrorType::RateLimit as i32);
    }
}
