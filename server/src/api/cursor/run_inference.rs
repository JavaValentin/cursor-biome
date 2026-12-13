//! Serves Cursor's `Inference` transport.
//!
//! Cursor's agent host reaches the model through one of two shapes:
//!
//! * `POST /aiserver.v1.InferenceService/Stream` - server streaming. The body is
//!   one [`InferenceStreamRequest`]; the response body is a stream of
//!   [`InferenceStreamResponse`] frames.
//! * `RunInference` - bidi. Over HTTP/1 Cursor opens the response half with
//!   `RunInferenceSSE` (body = `BidiRequestId`) and pushes every client message
//!   through `BidiAppend` as a `RunInferenceClientMessage`: a `run_request`,
//!   then one `invoke_model` per model call. The response half carries
//!   `RunInferenceServerMessage` frames whose payload is again an
//!   [`InferenceStreamResponse`].
//!
//! Both paths share [`run_inference`], so a provider event produces identical
//! wire output whichever transport Cursor picked.
use std::{collections::HashMap, convert::Infallible, sync::Arc};

use axum::{
    body::Body,
    extract::Extension,
    http::{header, HeaderValue, Response, StatusCode},
};
use bytes::Bytes;
use futures_util::StreamExt;
use tokio::sync::{mpsc, Mutex};
use tokio_util::sync::CancellationToken;

use crate::{
    cursor::protocol::{connect, proto::aiserver::v1 as ai, run_inference as ri},
    model::{
        ContentPart, ModelInvocation, ModelRequest, ModelSpec, ProjectedContent, ProjectedMessage,
        PromptSpec, Role, ToolCallContent, ToolDefinition, ToolResultContent, Usage,
    },
    provider::{ModelEvent, Provider},
    store::Store,
    Error, Result,
};

/// Live bidi runs, keyed by Cursor's request id.
///
/// Cursor opens the response stream and the append channel independently and in
/// either order, so a session exists before either side arrives.
#[derive(Clone)]
pub struct RunInferenceSessions {
    inner: Arc<Sessions>,
}

struct Sessions {
    store: Store,
    provider: Arc<dyn Provider>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// Cursor reuses an invocation id when it retries a turn, and it can also
    /// run the same invocation twice. The call log needs a unique id per
    /// provider call, so every attempt takes the next number from here.
    next_attempt: std::sync::atomic::AtomicU64,
}

struct Session {
    request_id: String,
    state: std::sync::Mutex<SessionState>,
    last_activity_ms: std::sync::atomic::AtomicU64,
}

/// Capability overrides for one run.
///
/// The gateway runs every capability Cursor offers, because tools execute back
/// in Cursor's own agent host rather than here. Turning them on is therefore a
/// statement about *capability*, not permission: a tool only appears if the
/// model can actually call it and Cursor can actually service it.
fn flag_overrides() -> Vec<(String, String)> {
    let mut flags: Vec<(String, String)> = Vec::new();
    let enable = |flags: &mut Vec<(String, String)>, name: &str| {
        flags.push((name.to_string(), "true".to_string()));
    };

    // Goals: `/goal` refuses to arm without the CreateGoal tool.
    enable(&mut flags, "enableGoalTools");
    enable(&mut flags, "createGoalRefusesActiveGoal");
    enable(&mut flags, "goalRefusedToolCallsCountAsIdle");

    // Subagents: the local loop builds these client-side.
    enable(&mut flags, "useClientSideSubagent");
    enable(&mut flags, "enableAwaitForSubagents");
    enable(&mut flags, "enableBoundedSubagentAwait");
    enable(&mut flags, "enableNestedSubagents");
    enable(&mut flags, "enableExploreSubagent");
    enable(&mut flags, "enableDebugSubagent");
    enable(&mut flags, "enableShellSubagent");
    enable(&mut flags, "enableSecurityReviewSubagent");
    enable(&mut flags, "enableReviewAgentNaturalLanguageDescription");
    enable(&mut flags, "updateCurrentStepOnAllSubagents");
    enable(&mut flags, "taskReportsEmptySubagentOutput");
    enable(&mut flags, "defaultSubagentsRunInBackground");

    // Modes and conversation features.
    enable(&mut flags, "enableMultitaskMode");
    enable(&mut flags, "enableAgentChatLinks");
    enable(&mut flags, "enableAskQuestionTool");
    enable(&mut flags, "enableAffirmativePlanLanguage");

    // MCP: tools are executed by Cursor's MCP client, so the file system tool
    // and the meta-tools only need to be advertised.
    enable(&mut flags, "enableMCPFileSystem");
    enable(&mut flags, "mcpSymbolicToolCalls");

    // Edits and shell behaviour the local loop otherwise degrades.
    enable(&mut flags, "enableReadFileExplicitOffsetLimitDescription");
    enable(&mut flags, "enableReadToolNegativeOffset");
    enable(&mut flags, "enableShellBlockUntilMsComposer");
    enable(&mut flags, "enableEmptyResponseRetry");
    enable(&mut flags, "enableCoAuthoredByTrailer");
    enable(&mut flags, "enableTrackedGitRepoState");

    // A real string profile, not a bool: the flag table types it as a string.
    flags.push((
        "dynamicToolProfile".to_string(),
        crate::cursor::protocol::feature_flags::DYNAMIC_TOOL_PROFILE.to_string(),
    ));
    flags
}

/// What a run resolved to, captured when `run_ready` was answered.
#[derive(Clone)]
struct RunContext {
    model_id: String,
    conversation_id: String,
}

#[derive(Default)]
struct SessionState {
    frames: Vec<Bytes>,
    subscribers: Vec<mpsc::UnboundedSender<Bytes>>,
    invocations: HashMap<String, CancellationToken>,
    closed: bool,
    next_seq: u64,
    /// Model chosen by the `run_request`. Cursor strips the model id from every
    /// `invoke_model`, so this is the only place it can come from.
    run_model: Option<RunContext>,
    /// Frames already delivered through `RunInferencePoll`. The poll transport
    /// rejects a repeat seqno, so each poll may only send what the client has
    /// not seen yet.
    polled: usize,
}

impl RunInferenceSessions {
    pub fn new(store: Store, provider: Arc<dyn Provider>) -> Self {
        Self {
            inner: Arc::new(Sessions {
                store,
                provider,
                sessions: Mutex::new(HashMap::new()),
                next_attempt: std::sync::atomic::AtomicU64::new(1),
            }),
        }
    }

    /// Whether this gateway is responsible for the model. Anything else is
    /// forwarded to Cursor's own backend untouched.
    pub async fn owns_model(&self, model_id: &str) -> bool {
        if model_id.starts_with(crate::plugin::ADAPTER_ID_PREFIX) {
            return true;
        }
        matches!(self.inner.store.model(model_id).await, Ok(Some(_)))
    }

    async fn session(&self, request_id: &str) -> Arc<Session> {
        let mut sessions = self.inner.sessions.lock().await;
        sessions
            .entry(request_id.to_string())
            .or_insert_with(|| {
                Arc::new(Session {
                    request_id: request_id.to_string(),
                    state: std::sync::Mutex::new(SessionState::default()),
                    last_activity_ms: std::sync::atomic::AtomicU64::new(now_ms()),
                })
            })
            .clone()
    }

    async fn remove(&self, request_id: &str) {
        self.inner.sessions.lock().await.remove(request_id);
    }

    /// A per-attempt call id. The Cursor-side invocation id is kept as the run
    /// id so traces stay readable, but the call itself is unique.
    /// Prompt metadata for a requested model.
    ///
    /// Cursor's local loop refuses any run whose `resolvedModel` has no prompt
    /// metadata, so every `run_ready` must carry it. It is derived from the
    /// model actually configured for this id, falling back to the requested id.
    async fn prompt_metadata(
        &self,
        requested: Option<&ri::InferenceRequestedModel>,
    ) -> ri::RunInferencePromptModelMetadata {
        let model_id = requested
            .map(|model| model.model_id.as_str())
            .unwrap_or_default();
        let effort = requested.and_then(|model| {
            model
                .parameters
                .iter()
                .find(|parameter| parameter.id == "effort" || parameter.id == "reasoning")
                .map(|parameter| parameter.value.clone())
        });
        let configured = if model_id.is_empty() {
            None
        } else {
            self.inner.store.model(model_id).await.ok().flatten()
        };
        match configured {
            Some(model) => ri::RunInferencePromptModelMetadata::for_model(
                &model.model_id,
                Some(model.display_name.as_str()),
                effort.as_deref(),
            ),
            None => {
                ri::RunInferencePromptModelMetadata::for_model(model_id, None, effort.as_deref())
            }
        }
    }

    fn next_call_id(&self, request_id: &str, invocation_id: &str) -> String {
        let attempt = self
            .inner
            .next_attempt
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{request_id}/{invocation_id}#{attempt}")
    }
}

/// Cursor aborts a run whose stream goes quiet. A reasoning model can think for
/// a minute before its first token, so keep the stream warm while an invocation
/// is in flight. The heartbeat also carries the seqno the client last saw, which
/// is what makes speculative writes safe to enable.
fn spawn_heartbeat(session: Arc<Session>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(10));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let busy = session
                .state
                .lock()
                .map(|state| !state.invocations.is_empty() && !state.closed)
                .unwrap_or(false);
            if !busy {
                return;
            }
            let quiet = now_ms().saturating_sub(
                session
                    .last_activity_ms
                    .load(std::sync::atomic::Ordering::Relaxed),
            );
            if quiet < 5_000 {
                continue;
            }
            session.emit(ri::run_inference_server_message::Message::Heartbeat(
                ri::RunInferenceHeartbeat {
                    accepts_speculative_invocations: false,
                    accepts_compressed_speculative_invocations: false,
                    client_seq_acked: 0,
                },
            ));
        }
    });
}

impl Session {
    fn emit(&self, message: ri::run_inference_server_message::Message) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.closed {
            return false;
        }
        state.next_seq += 1;
        let frame = ri::RunInferenceServerMessage {
            message: Some(message),
            seq: state.next_seq,
        };
        drop(state);
        match connect::encode_message(&frame) {
            Ok(bytes) => self.push(bytes),
            Err(error) => {
                tracing::warn!(%error, request_id = %self.request_id, "RunInference frame encode failed");
                false
            }
        }
    }

    fn emit_part(&self, invocation_id: &str, part: ri::InferenceStreamResponse) -> bool {
        self.emit(
            ri::run_inference_server_message::Message::InvocationResponse(
                ri::RunInferenceInvocationResponse {
                    invocation_id: invocation_id.to_string(),
                    response: Some(part),
                },
            ),
        )
    }

    fn push(&self, bytes: Bytes) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.closed {
            return false;
        }
        state.frames.push(bytes.clone());
        state
            .subscribers
            .retain(|subscriber| subscriber.send(bytes.clone()).is_ok());
        drop(state);
        self.last_activity_ms
            .store(now_ms(), std::sync::atomic::Ordering::Relaxed);
        true
    }

    fn set_run_context(&self, context: RunContext) {
        if let Ok(mut state) = self.state.lock() {
            state.run_model = Some(context);
        }
    }

    fn run_context(&self) -> Option<RunContext> {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.run_model.clone())
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<Bytes> {
        let (sender, receiver) = mpsc::unbounded_channel();
        if let Ok(mut state) = self.state.lock() {
            for frame in &state.frames {
                let _ = sender.send(frame.clone());
            }
            if !state.closed {
                state.subscribers.push(sender);
            }
        }
        receiver
    }

    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            state.subscribers.clear();
        }
    }

    fn cancel_all(&self) {
        if let Ok(state) = self.state.lock() {
            for token in state.invocations.values() {
                token.cancel();
            }
        }
    }

    fn register(&self, invocation_id: String, token: CancellationToken) {
        if let Ok(mut state) = self.state.lock() {
            state.invocations.insert(invocation_id, token);
        }
    }

    fn unregister(&self, invocation_id: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.invocations.remove(invocation_id);
        }
    }

    fn cancel(&self, invocation_id: &str) {
        if let Ok(state) = self.state.lock() {
            if let Some(token) = state.invocations.get(invocation_id) {
                token.cancel();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP entry points
// ---------------------------------------------------------------------------

/// `InferenceService/Stream`: one request in, a stream of response parts out.
pub async fn stream(
    Extension(sessions): Extension<RunInferenceSessions>,
    request: axum::http::Request<Body>,
) -> Result<Response<Body>> {
    let body = read_first_frame(request.into_body()).await?;
    let request: ri::InferenceStreamRequest = connect::decode_unary(&body)?;
    tracing::info!(
        model = request.model_id.as_deref().unwrap_or(""),
        messages = request.messages.len(),
        tools = request.tools.len(),
        "InferenceService/Stream opened"
    );

    let invocation_id = request.invocation_id.clone().unwrap_or_default();
    let (sender, receiver) = mpsc::unbounded_channel::<Bytes>();

    // The provider is driven concurrently with the response body, so deltas
    // reach Cursor as they are produced instead of after the call finishes.
    tokio::spawn(stream_into(sessions, request, invocation_id, sender));

    let body = Body::from_stream(futures_util::stream::unfold(
        receiver,
        |mut receiver| async move {
            receiver
                .recv()
                .await
                .map(|bytes| (Ok::<_, Infallible>(bytes), receiver))
        },
    ));
    Ok(connect_stream_response(body))
}

/// Runs one model call, forwarding every part into `sender` and closing the
/// stream with the Connect end-of-stream envelope.
async fn stream_into(
    sessions: RunInferenceSessions,
    request: ri::InferenceStreamRequest,
    invocation_id: String,
    sender: mpsc::UnboundedSender<Bytes>,
) {
    let mut send = |part: ri::InferenceStreamResponse| -> bool {
        connect::encode_message(&part)
            .map(|bytes| sender.send(bytes).is_ok())
            .unwrap_or(false)
    };
    let call_id = match request.invocation_id.clone() {
        Some(id) => sessions.next_call_id(&invocation_id, &id),
        None => sessions.next_call_id(&invocation_id, "stream"),
    };
    match run_inference(
        &sessions.inner.store,
        sessions.inner.provider.clone(),
        &request,
        CallIdentity {
            call_id,
            conversation_id: invocation_id.clone(),
            // `Stream` is a single-shot RPC; the model travels in its own body.
            run_model: request
                .requested_model
                .as_ref()
                .map(|model| model.model_id.clone()),
        },
        "stream",
        &mut send,
    )
    .await
    {
        Ok(()) => {}
        Err(error) => {
            tracing::warn!(%error, "InferenceService/Stream failed");
            send(ri::InferenceStreamResponse {
                response: Some(ri::inference_stream_response::Response::Error(
                    ri::InferenceStreamError::classify(error.to_string()),
                )),
            });
        }
    }
    let _ = sender.send(connect::encode_end_stream());
}
/// `InferenceService/RunInferenceSSE`: the response half of a bidi run.
pub async fn run_sse(
    Extension(sessions): Extension<RunInferenceSessions>,
    request: axum::http::Request<Body>,
) -> Result<Response<Body>> {
    // Respond before touching the request body. Cursor keeps the request half of
    // this stream open and flushes it only after it sees response headers, so
    // awaiting the body here deadlocks the run: the client waits for headers,
    // we wait for the body, and the turn hangs with no frames ever emitted.
    let body = request.into_body();
    let stream = async_stream::stream! {
        let request_id = match read_first_frame(body).await {
            Ok(body) => match connect::decode_unary::<ai::BidiRequestId>(&body) {
                Ok(request) if !request.request_id.is_empty() => request.request_id,
                Ok(_) => {
                    yield Ok::<_, Infallible>(connect::encode_error_end_stream(
                        &connect::ConnectStreamError {
                            code: connect::ConnectCode::InvalidArgument,
                            message: "RunInferenceSSE request_id is required".into(),
                            details: Vec::new(),
                        },
                    ).unwrap_or_else(|_| connect::encode_end_stream()));
                    return;
                }
                Err(error) => {
                    tracing::warn!(%error, "RunInferenceSSE request body did not decode");
                    yield Ok::<_, Infallible>(connect::encode_end_stream());
                    return;
                }
            },
            Err(error) => {
                tracing::warn!(%error, "RunInferenceSSE request body read failed");
                yield Ok::<_, Infallible>(connect::encode_end_stream());
                return;
            }
        };
        let session = sessions.session(&request_id).await;
        tracing::info!(%request_id, "RunInferenceSSE stream opened");
        let mut frames = session.subscribe();
        while let Some(bytes) = frames.recv().await {
            let terminal = bytes
                .first()
                .is_some_and(|flags| flags & connect::END_STREAM_FLAG != 0);
            yield Ok::<_, Infallible>(bytes);
            if terminal {
                return;
            }
        }
        sessions.remove(&request_id).await;
    };
    Ok(connect_stream_response(Body::from_stream(stream)))
}

/// `InferenceService/RunInferencePoll`: the polling alternative to SSE.
///
/// The client keeps a single monotonically increasing sequence across polls, so
/// the reply indexes the session's frame history.
pub async fn run_poll(
    Extension(sessions): Extension<RunInferenceSessions>,
    request: axum::http::Request<Body>,
) -> Result<Response<Body>> {
    let body = read_first_frame(request.into_body()).await?;
    let request: ai::BidiPollRequest = connect::decode_unary(&body)?;
    let request_id = request
        .request_id
        .map(|id| id.request_id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::Protocol("RunInferencePoll request_id is required".into()))?;
    let session = sessions.session(&request_id).await;
    // `RunInferencePoll` is a streaming RPC: each poll returns only the frames
    // this client has not received, then the connection ends. Cursor refuses a
    // repeated seqno, so the cursor advances exactly over what was handed out.
    let (frames, closed) = {
        let mut state = session
            .state
            .lock()
            .map_err(|_| Error::Protocol("RunInference session poisoned".into()))?;
        let pending = state.frames[state.polled..].to_vec();
        state.polled = state.frames.len();
        (pending, state.closed)
    };
    if frames.is_empty() && !closed && request.start_request {
        session.emit(ri::run_inference_server_message::Message::RunReady(
            ri::RunInferenceRunReady {
                resolved_model: None,
                supports_self_summary: false,
                routed_model_display_name: None,
                // Poll is a fallback path; it has no requested model at this
                // point, so the generic family is advertised rather than none.
                prompt_model_metadata: Some(ri::RunInferencePromptModelMetadata::for_model(
                    "", None, None,
                )),
                accepts_client_heartbeat: true,
                accepts_agent_events: false,
                accepts_aborted_finish: true,
                accepts_tool_call_events: false,
            },
        ));
    }
    let mut body = Vec::new();
    for (offset, frame) in frames.iter().enumerate() {
        let response = ai::BidiPollResponse {
            seqno: offset as i64,
            data: hex::encode(payload_of(frame)),
            eof: false,
        };
        body.extend(connect::encode_message(&response)?);
    }
    if closed && frames.is_empty() {
        body.extend(connect::encode_message(&ai::BidiPollResponse {
            seqno: 0,
            data: String::new(),
            eof: true,
        })?);
    }
    Ok(connect_stream_response(Body::from(body)))
}

/// Unwraps the Connect envelope so a poll response reports the frame's own
/// sequence number rather than the envelope length.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Unwraps the Connect envelope so a poll response reports the frame's own
/// sequence number rather than the envelope length.
fn payload_of(frame: &Bytes) -> &[u8] {
    if frame.len() >= 5 {
        &frame[5..]
    } else {
        frame.as_ref()
    }
}

/// Answers one `BidiAppend` that carries a `RunInferenceClientMessage`.
///
/// The append is acknowledged immediately, as Cursor's transport expects; model
/// work runs on a task and reaches the client through `RunInferenceSSE`.
pub async fn append(
    sessions: &RunInferenceSessions,
    request: ai::BidiAppendRequest,
    message: ri::RunInferenceClientMessage,
) -> Result<ai::BidiAppendResponse> {
    let request_id = request
        .request_id
        .as_ref()
        .map(|id| id.request_id.clone())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::Protocol("BidiAppend request_id is required".into()))?;
    let session = sessions.session(&request_id).await;
    dispatch(sessions, &session, message).await;
    Ok(ai::BidiAppendResponse {})
}

/// Applies one client message to a session. Shared by the append path and the
/// streamed-request path.
async fn dispatch(
    sessions: &RunInferenceSessions,
    session: &Arc<Session>,
    message: ri::RunInferenceClientMessage,
) {
    let request_id = session.request_id.clone();
    match message.message {
        Some(ri::run_inference_client_message::Message::RunRequest(run)) => {
            let run = *run;
            tracing::info!(
                request_id = %request_id,
                conversation_id = %run.conversation_id,
                model = run
                    .requested_model
                    .as_ref()
                    .map(|model| model.model_id.as_str())
                    .unwrap_or(""),
                mode = run
                    .agent_mode
                    .as_deref()
                    .or(run.turn_agent_mode.as_deref())
                    .unwrap_or(""),
                "RunInference run_request"
            );
            // The run is accepted; this is what ends Cursor's "planning" wait.
            let overrides = flag_overrides();
            session.set_run_context(RunContext {
                model_id: run
                    .requested_model
                    .as_ref()
                    .map(|model| model.model_id.clone())
                    .unwrap_or_default(),
                conversation_id: run.conversation_id.clone(),
            });
            let mut prompt_model_metadata =
                sessions.prompt_metadata(run.requested_model.as_ref()).await;
            // Cursor builds its toolset from these flags; leaving the map empty
            // makes it fall back to an all-static, capability-free layout.
            prompt_model_metadata.feature_flags =
                crate::cursor::protocol::feature_flags::evaluate(&overrides);
            tracing::info!(
                request_id = %request_id,
                vendor = %prompt_model_metadata.vendor,
                prompt_version = %prompt_model_metadata.prompt_version,
                "RunInference run_ready prompt metadata"
            );
            session.emit(ri::run_inference_server_message::Message::RunReady(
                ri::RunInferenceRunReady {
                    resolved_model: run.requested_model,
                    supports_self_summary: false,
                    routed_model_display_name: None,
                    prompt_model_metadata: Some(prompt_model_metadata),
                    accepts_client_heartbeat: true,
                    accepts_agent_events: false,
                    accepts_aborted_finish: true,
                    accepts_tool_call_events: false,
                },
            ));
            spawn_heartbeat(Arc::clone(session));
        }
        Some(ri::run_inference_client_message::Message::InvokeModel(invoke)) => {
            let invoke = *invoke;
            let invocation_id = invoke.invocation_id.clone();
            let cancellation = CancellationToken::new();
            session.register(invocation_id.clone(), cancellation.clone());
            let call_id = sessions.next_call_id(&request_id, &invocation_id);
            let context = session.run_context();
            let session = Arc::clone(session);
            let store = sessions.inner.store.clone();
            let provider = sessions.inner.provider.clone();
            tokio::spawn(async move {
                invoke_model(
                    &store,
                    provider,
                    &session,
                    invoke,
                    call_id,
                    context,
                    cancellation,
                )
                .await;
                session.unregister(&invocation_id);
            });
        }
        Some(ri::run_inference_client_message::Message::ClientHeartbeat(_)) => {
            session.emit(ri::run_inference_server_message::Message::Heartbeat(
                ri::RunInferenceHeartbeat {
                    accepts_speculative_invocations: false,
                    accepts_compressed_speculative_invocations: false,
                    client_seq_acked: message.append_seq,
                },
            ));
        }
        Some(ri::run_inference_client_message::Message::CancelInvocation(cancel)) => {
            tracing::info!(
                request_id = %request_id,
                invocation_id = %cancel.invocation_id,
                "RunInference cancel_invocation"
            );
            session.cancel(&cancel.invocation_id);
        }
        Some(ri::run_inference_client_message::Message::FinishRun(finish)) => {
            tracing::info!(
                request_id = %request_id,
                aborted = finish.aborted,
                "RunInference finish_run"
            );
            session.cancel_all();
            session.push(connect::encode_end_stream());
            session.close();
        }
        Some(ri::run_inference_client_message::Message::AgentEvent(event)) => {
            tracing::debug!(
                request_id = %request_id,
                method = %event.method_name,
                "RunInference agent_event"
            );
        }
        Some(ri::run_inference_client_message::Message::Resume(_)) | None => {}
    }
}

// ---------------------------------------------------------------------------
// One model call, converted to Cursor response parts
// ---------------------------------------------------------------------------

async fn invoke_model(
    store: &Store,
    provider: Arc<dyn Provider>,
    session: &Session,
    invoke: ri::RunInferenceInvokeModel,
    call_id: String,
    context: Option<RunContext>,
    cancellation: CancellationToken,
) {
    let invocation_id = invoke.invocation_id.clone();
    let Some(request) = invoke.request else {
        tracing::warn!(%invocation_id, "invoke_model carries no request");
        session.emit(ri::run_inference_server_message::Message::InvocationEnd(
            ri::RunInferenceInvocationEnd {
                invocation_id,
                error: Some(ri::RunInferenceInvocationError {
                    code: 3,
                    message: "invoke_model carries no request".into(),
                }),
            },
        ));
        return;
    };

    let mut send = |part| session.emit_part(&invocation_id, part);
    let outcome = run_inference_with_cancel(
        store,
        provider,
        &request,
        CallIdentity {
            call_id,
            // The conversation belongs to the run; the invoke carries none.
            conversation_id: context
                .as_ref()
                .map(|run| run.conversation_id.clone())
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| invocation_id.clone()),
            run_model: context.map(|run| run.model_id),
        },
        "run_inference",
        &mut send,
        cancellation.clone(),
    )
    .await;

    match outcome {
        Ok(()) => {
            send(text_part(String::new(), true));
            session.emit(ri::run_inference_server_message::Message::InvocationEnd(
                ri::RunInferenceInvocationEnd {
                    invocation_id,
                    error: None,
                },
            ));
        }
        Err(_) if cancellation.is_cancelled() => {
            tracing::info!(%invocation_id, "RunInference invocation cancelled");
            session.emit(ri::run_inference_server_message::Message::InvocationEnd(
                ri::RunInferenceInvocationEnd {
                    invocation_id,
                    error: None,
                },
            ));
        }
        Err(error) => {
            tracing::warn!(%invocation_id, %error, "RunInference invocation failed");
            send(ri::InferenceStreamResponse {
                response: Some(ri::inference_stream_response::Response::Error(
                    ri::InferenceStreamError::classify(error.to_string()),
                )),
            });
            session.emit(ri::run_inference_server_message::Message::InvocationEnd(
                ri::RunInferenceInvocationEnd {
                    invocation_id,
                    error: Some(ri::RunInferenceInvocationError {
                        code: 13,
                        message: error.to_string(),
                    }),
                },
            ));
        }
    }
}

/// Drives one provider call and pushes Cursor response parts through `send`.
async fn run_inference(
    store: &Store,
    provider: Arc<dyn Provider>,
    request: &ri::InferenceStreamRequest,
    call: CallIdentity,
    label: &str,
    send: &mut impl FnMut(ri::InferenceStreamResponse) -> bool,
) -> Result<()> {
    run_inference_with_cancel(
        store,
        provider,
        request,
        call,
        label,
        send,
        CancellationToken::new(),
    )
    .await
}

async fn run_inference_with_cancel(
    store: &Store,
    provider: Arc<dyn Provider>,
    request: &ri::InferenceStreamRequest,
    call: CallIdentity,
    label: &str,
    send: &mut impl FnMut(ri::InferenceStreamResponse) -> bool,
    cancellation: CancellationToken,
) -> Result<()> {
    let invocation = build_invocation(store, request, &call).await?;
    let mut stream = provider.stream(invocation, cancellation);

    // Tool calls accumulate arguments; the completing part repeats the full
    // text so a client that only acted on it still gets valid JSON.
    let mut tools: HashMap<usize, StreamingTool> = HashMap::new();
    let mut saw_output = false;

    while let Some(event) = stream.next().await {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                tracing::warn!(label, %error, "provider stream failed");
                return Err(error);
            }
        };
        match event {
            ModelEvent::TextDelta(text) => {
                saw_output = true;
                if !send(text_part(text, false)) {
                    return Ok(());
                }
            }
            ModelEvent::ThinkingDelta(text) => {
                saw_output = true;
                if !send(thinking_part(text)) {
                    return Ok(());
                }
            }
            ModelEvent::ToolCallStart {
                index,
                call_id,
                name,
            } => {
                saw_output = true;
                let tool = tools.entry(index).or_default();
                tool.call_id = call_id.clone();
                tool.name = name.clone();
                if !send(tool_part(&call_id, &name, "", false, index)) {
                    return Ok(());
                }
            }
            ModelEvent::ToolCallArgumentsDelta { index, delta } => {
                let tool = tools.entry(index).or_default();
                tool.args.push_str(&delta);
                if !send(tool_part(&tool.call_id, "", &delta, false, index)) {
                    return Ok(());
                }
            }
            ModelEvent::ToolCallEnd { index } => {
                let Some(tool) = tools.get(&index).cloned() else {
                    continue;
                };
                if !send(tool_part(
                    &tool.call_id,
                    &tool.name,
                    &tool.args,
                    true,
                    index,
                )) {
                    return Ok(());
                }
            }
            ModelEvent::Usage(usage) => {
                if !send(usage_part(&usage)) {
                    return Ok(());
                }
            }
            ModelEvent::Done(_) => break,
            ModelEvent::Start { .. }
            | ModelEvent::TextStart
            | ModelEvent::TextEnd
            | ModelEvent::ThinkingStart
            | ModelEvent::ThinkingEnd
            | ModelEvent::ProviderReplayState(_) => {}
        }
    }

    if !saw_output {
        tracing::warn!(label, "provider produced no output");
    }
    Ok(())
}

/// Identifies one provider call on one run.
#[derive(Clone)]
struct CallIdentity {
    call_id: String,
    conversation_id: String,
    /// Resolved by the run; `invoke_model` frames never carry it.
    run_model: Option<String>,
}

#[derive(Clone, Default)]
struct StreamingTool {
    call_id: String,
    name: String,
    args: String,
}

fn text_part(text: String, is_final: bool) -> ri::InferenceStreamResponse {
    ri::InferenceStreamResponse {
        response: Some(ri::inference_stream_response::Response::TextPart(
            ri::InferenceTextStreamPart { text, is_final },
        )),
    }
}

fn thinking_part(text: String) -> ri::InferenceStreamResponse {
    ri::InferenceStreamResponse {
        response: Some(ri::inference_stream_response::Response::ThinkingPart(
            ri::InferenceThinkingStreamPart {
                text,
                signature: None,
                is_final: false,
                is_already_summarized: false,
                model_name: None,
                redacted_data: None,
            },
        )),
    }
}

fn tool_part(
    call_id: &str,
    tool_name: &str,
    args: &str,
    is_complete: bool,
    index: usize,
) -> ri::InferenceStreamResponse {
    ri::InferenceStreamResponse {
        response: Some(ri::inference_stream_response::Response::ToolCallPart(
            ri::InferenceToolCallStreamPart {
                tool_call_id: call_id.to_string(),
                tool_name: tool_name.to_string(),
                args: args.to_string(),
                is_complete,
                tool_index: Some(index as i32),
            },
        )),
    }
}

fn usage_part(usage: &Usage) -> ri::InferenceStreamResponse {
    let prompt = usage.input_tokens.unwrap_or_default().min(i32::MAX as u64) as i32;
    let completion = usage.output_tokens.unwrap_or_default().min(i32::MAX as u64) as i32;
    let total = usage
        .total_tokens
        .map(|total| total.min(i32::MAX as u64) as i32)
        .unwrap_or_else(|| prompt.saturating_add(completion));
    ri::InferenceStreamResponse {
        response: Some(ri::inference_stream_response::Response::Usage(
            ri::InferenceUsageInfo {
                prompt_tokens: prompt,
                completion_tokens: completion,
                total_tokens: Some(total),
            },
        )),
    }
}

// ---------------------------------------------------------------------------
// Request conversion
// ---------------------------------------------------------------------------

/// Resolves Cursor's requested model to a configured provider model and turns
/// the inference messages into the gateway's canonical history, so popup
/// options, the compaction budget and the provider payload are identical to the
/// legacy agent path.
async fn build_invocation(
    store: &Store,
    request: &ri::InferenceStreamRequest,
    call: &CallIdentity,
) -> Result<ModelInvocation> {
    let requested = request.requested_model.as_ref();
    let model_id = requested
        .map(|model| model.model_id.clone())
        .or_else(|| request.model_id.clone())
        .filter(|model| !model.is_empty())
        // Cursor clears the model from every invoke, so fall back to the model
        // the run resolved to when `run_ready` was answered.
        .or_else(|| call.run_model.clone())
        .filter(|model| !model.is_empty())
        .ok_or_else(|| Error::Protocol("inference request carries no model id".into()))?;

    let configured = store
        .model(&model_id)
        .await?
        .ok_or_else(|| Error::Provider(format!("unknown model: {model_id}")))?;

    // Reuse the legacy parser for the parameter ids Cursor sends (effort,
    // fast, context, temperature, max output) so both transports agree.
    let mut spec = ModelSpec::new(model_id.clone());
    for parameter in requested
        .map(|model| model.parameters.as_slice())
        .unwrap_or_default()
    {
        apply_parameter(&mut spec, parameter)?;
    }
    if requested.is_some_and(|model| model.max_mode) {
        spec.reasoning.enabled = true;
    }
    configured.configure(&mut spec);
    spec.max_output_tokens = configured.resolve_max_output_tokens(spec.max_output_tokens);
    spec.extra_params = configured.extra_params().clone();

    let history = convert_messages(&request.messages)?;
    if history.is_empty() {
        return Err(Error::Protocol(
            "inference request carries no messages".into(),
        ));
    }
    let tools = request
        .tools
        .iter()
        .map(|tool| ToolDefinition {
            name: tool.name.clone(),
            description: tool.description.clone(),
            parameters: tool
                .parameters
                .as_ref()
                .map(struct_to_value)
                .unwrap_or_else(|| serde_json::json!({"type": "object", "properties": {}})),
        })
        .collect();

    let conversation_id = request
        .conversation_id
        .clone()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| call.conversation_id.clone());

    Ok(ModelInvocation {
        call_id: call.call_id.clone(),
        run_id: conversation_id.clone(),
        conversation_id,
        provider_call_index: 0,
        request: ModelRequest {
            prompt: PromptSpec {
                instructions: String::new(),
                tools,
            },
            model: spec,
            history,
        },
    })
}

/// Applies one Cursor model parameter. Mirrors the agent parser, so a parameter
/// the model picker offers behaves the same on both transports.
fn apply_parameter(
    spec: &mut ModelSpec,
    parameter: &ri::InferenceModelParameterValue,
) -> Result<()> {
    match parameter.id.as_str() {
        "effort" | "reasoning" => {
            let effort = parameter.value.trim();
            spec.reasoning.effort =
                (effort != "none" && !effort.is_empty()).then(|| effort.to_string());
            spec.reasoning.enabled |= spec.reasoning.effort.is_some();
        }
        "thinking" => {
            spec.reasoning.enabled = parse_bool(&parameter.value);
            spec.reasoning_explicit = true;
        }
        "fast" => {
            if parse_bool(&parameter.value) {
                spec.latency = crate::model::ModelLatency::Fast(String::new());
            }
        }
        "context" => {
            spec.context_window_tokens = Some(
                crate::model::parse_token_count(&parameter.value).ok_or_else(|| {
                    Error::Protocol(format!(
                        "invalid Cursor context token count: {}",
                        parameter.value
                    ))
                })?,
            );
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
        "max_output_tokens" | "maxTokens" => {
            spec.max_output_tokens = Some(
                crate::model::parse_token_count(&parameter.value).ok_or_else(|| {
                    Error::Protocol(format!(
                        "invalid Cursor max output tokens: {}",
                        parameter.value
                    ))
                })?,
            );
        }
        // Unknown parameters are ignored rather than rejected: Cursor adds ids
        // over time and a new one must not break the run.
        _ => {}
    }
    Ok(())
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

fn convert_messages(messages: &[ri::InferenceCoreMessage]) -> Result<Vec<ProjectedMessage>> {
    let mut history = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        let role = role_of(message.role);
        let thinking = message
            .reasoning_parts
            .iter()
            .map(|part| part.text.as_str())
            .collect::<Vec<_>>()
            .join("");
        let calls: Vec<ToolCallContent> = message
            .tool_calls
            .iter()
            .enumerate()
            .map(|(position, call)| ToolCallContent {
                index: position,
                call_id: call.effective_call_id(),
                name: call.tool_name.clone(),
                arguments: call
                    .args
                    .as_ref()
                    .map(struct_to_value)
                    .unwrap_or(serde_json::Value::Null),
            })
            .collect();

        let content = match message.content.as_ref() {
            Some(ri::inference_core_message::Content::Text(text)) => {
                ProjectedContent::Parts(vec![ContentPart::Text { text: text.clone() }])
            }
            Some(ri::inference_core_message::Content::Parts(parts)) => {
                let parts = parts
                    .parts
                    .iter()
                    .filter_map(part_content)
                    .collect::<Vec<_>>();
                ProjectedContent::Parts(parts)
            }
            Some(ri::inference_core_message::Content::ToolContent(tool)) => {
                // One message may carry several results; each becomes its own
                // canonical tool message so call/result pairing survives.
                for part in &tool.parts {
                    history.push(ProjectedMessage {
                        message_id: format!("inference-{index}-{}", part.tool_call_id),
                        role: Role::Tool,
                        content: ProjectedContent::ToolResult(ToolResultContent {
                            call_id: part.tool_call_id.clone(),
                            name: part.tool_name.clone(),
                            content: part.result.as_ref().map(result_text).unwrap_or_default(),
                            is_error: part.is_error,
                            image: None,
                            provider_parts: Vec::new(),
                        }),
                    });
                }
                continue;
            }
            None => ProjectedContent::Parts(Vec::new()),
        };

        if role == Role::Assistant {
            let text = message_text(&content);
            if calls.is_empty() && text.is_empty() && thinking.is_empty() {
                continue;
            }
            history.push(ProjectedMessage {
                message_id: format!("inference-{index}"),
                role,
                content: ProjectedContent::Assistant {
                    text,
                    thinking,
                    replay_state: None,
                    calls,
                },
            });
        } else {
            history.push(ProjectedMessage {
                message_id: format!("inference-{index}"),
                role,
                content,
            });
        }
    }
    Ok(history)
}

fn message_text(content: &ProjectedContent) -> String {
    let ProjectedContent::Parts(parts) = content else {
        return String::new();
    };
    parts
        .iter()
        .filter_map(|part| match part {
            ContentPart::Text { text } => Some(text.as_str()),
            ContentPart::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn part_content(part: &ri::InferenceContentPart) -> Option<ContentPart> {
    match part.part.as_ref()? {
        ri::inference_content_part::Part::Text(text) => Some(ContentPart::Text {
            text: text.text.clone(),
        }),
        ri::inference_content_part::Part::Image(image) => Some(ContentPart::Image {
            mime_type: image.mime_type.clone(),
            data: decode_base64(&image.data),
        }),
        // Files become text so a model without file-part support still sees
        // their content instead of silently losing it.
        ri::inference_content_part::Part::File(file) => Some(ContentPart::Text {
            text: String::from_utf8_lossy(&decode_base64(&file.data)).into_owned(),
        }),
    }
}

fn decode_base64(value: &str) -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(value)
        .unwrap_or_else(|_| value.as_bytes().to_vec())
}

fn role_of(role: i32) -> Role {
    match ri::InferenceMessageRole::try_from(role) {
        Ok(ri::InferenceMessageRole::Assistant) => Role::Assistant,
        Ok(ri::InferenceMessageRole::Tool) => Role::Tool,
        Ok(ri::InferenceMessageRole::System) => Role::System,
        _ => Role::User,
    }
}

fn struct_to_value(value: &prost_types::Struct) -> serde_json::Value {
    serde_json::Value::Object(
        value
            .fields
            .iter()
            .map(|(key, value)| (key.clone(), prost_value(value)))
            .collect(),
    )
}

fn prost_value(value: &prost_types::Value) -> serde_json::Value {
    use prost_types::value::Kind;
    match value.kind.as_ref() {
        None | Some(Kind::NullValue(_)) => serde_json::Value::Null,
        Some(Kind::NumberValue(value)) => serde_json::Number::from_f64(*value)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Some(Kind::StringValue(value)) => serde_json::Value::String(value.clone()),
        Some(Kind::BoolValue(value)) => serde_json::Value::Bool(*value),
        Some(Kind::StructValue(value)) => struct_to_value(value),
        Some(Kind::ListValue(value)) => {
            serde_json::Value::Array(value.values.iter().map(prost_value).collect())
        }
    }
}

/// Tool results arrive as a `Value`; strings pass through unchanged and
/// structured results are serialized as the JSON the tool returned.
fn result_text(value: &prost_types::Value) -> String {
    match value.kind.as_ref() {
        Some(prost_types::value::Kind::StringValue(text)) => text.clone(),
        _ => prost_value(value).to_string(),
    }
}

impl ri::InferenceToolCall {
    /// Cursor omits the call id on some replays; a stable one keeps the
    /// assistant/tool pairing intact instead of dropping the call.
    fn effective_call_id(&self) -> String {
        if self.tool_call_id.is_empty() {
            format!("call_{}", self.tool_name)
        } else {
            self.tool_call_id.clone()
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn connect_stream_response(body: Body) -> Response<Body> {
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/connect+proto"),
    );
    response
        .headers_mut()
        .insert("connect-protocol-version", HeaderValue::from_static("1"));
    response
}

/// Reads exactly one Connect frame from a streaming request body.
///
/// Cursor holds the request half of a bidi stream open, so collecting the whole
/// body with `to_bytes` waits for an EOF that never comes: the handler then
/// never registers the run and the client hangs on "connecting". Reading just
/// the envelope and its payload is enough, and returns immediately.
async fn read_first_frame(body: Body) -> Result<Bytes> {
    let mut stream = body.into_data_stream();
    let mut buffer: Vec<u8> = Vec::with_capacity(1024);
    loop {
        // Do we already hold one complete frame?
        if buffer.len() >= 5 {
            let length = u32::from_be_bytes([buffer[1], buffer[2], buffer[3], buffer[4]]) as usize;
            if buffer.len() >= 5 + length {
                return Ok(Bytes::from(buffer[..5 + length].to_vec()));
            }
        }
        // Cursor sometimes sends the message unframed; a complete protobuf
        // message is indistinguishable from a prefix, so stop only on EOF.
        match stream.next().await {
            Some(Ok(chunk)) => buffer.extend_from_slice(&chunk),
            Some(Err(error)) => {
                return Err(Error::Protocol(format!(
                    "request body read failed: {error}"
                )))
            }
            None => return Ok(Bytes::from(buffer)),
        }
        if buffer.len() > 32 * 1024 * 1024 {
            return Err(Error::Protocol("request body exceeded 32 MiB".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The deadlock that broke every run: collecting the whole request body
    /// waits for an EOF Cursor never sends, because it keeps the bidi request
    /// half open. Reading one frame must return while the stream is still open.
    #[tokio::test]
    async fn reads_one_frame_without_waiting_for_the_stream_to_end() {
        let request = ai::BidiRequestId {
            request_id: "stream-idle".into(),
        };
        let frame = connect::encode_message(&request).unwrap();
        let body = Body::from_stream(
            futures_util::stream::once(async move { Ok::<_, std::io::Error>(frame) })
                .chain(futures_util::stream::pending()),
        );

        let read = tokio::time::timeout(std::time::Duration::from_secs(1), read_first_frame(body))
            .await
            .expect("reading one frame must not wait for end of stream")
            .unwrap();

        let decoded: ai::BidiRequestId = connect::decode_unary(&read).unwrap();
        assert_eq!(decoded.request_id, "stream-idle");
    }

    #[test]
    fn roles_map_to_canonical_roles() {
        assert_eq!(role_of(ri::InferenceMessageRole::User as i32), Role::User);
        assert_eq!(
            role_of(ri::InferenceMessageRole::Assistant as i32),
            Role::Assistant
        );
        assert_eq!(role_of(ri::InferenceMessageRole::Tool as i32), Role::Tool);
        assert_eq!(
            role_of(ri::InferenceMessageRole::System as i32),
            Role::System
        );
        assert_eq!(role_of(0), Role::User);
    }

    #[test]
    fn text_and_tool_messages_convert_without_losing_calls() {
        let messages = vec![
            ri::InferenceCoreMessage {
                role: ri::InferenceMessageRole::User as i32,
                tool_calls: Vec::new(),
                reasoning_parts: Vec::new(),
                content: Some(ri::inference_core_message::Content::Text("hi".into())),
            },
            ri::InferenceCoreMessage {
                role: ri::InferenceMessageRole::Assistant as i32,
                tool_calls: vec![ri::InferenceToolCall {
                    tool_call_id: "call_1".into(),
                    tool_name: "read_file".into(),
                    args: Some(prost_types::Struct {
                        fields: [(
                            "path".to_string(),
                            prost_types::Value {
                                kind: Some(prost_types::value::Kind::StringValue(
                                    "src/main.rs".into(),
                                )),
                            },
                        )]
                        .into_iter()
                        .collect(),
                    }),
                    raw_tool_call_args: None,
                }],
                reasoning_parts: vec![ri::InferenceReasoningPart {
                    is_redacted: false,
                    text: "thinking".into(),
                    signature: None,
                }],
                content: Some(ri::inference_core_message::Content::Text(String::new())),
            },
            ri::InferenceCoreMessage {
                role: ri::InferenceMessageRole::Tool as i32,
                tool_calls: Vec::new(),
                reasoning_parts: Vec::new(),
                content: Some(ri::inference_core_message::Content::ToolContent(
                    ri::InferenceToolResultContent {
                        parts: vec![ri::InferenceToolResultPart {
                            tool_call_id: "call_1".into(),
                            tool_name: "read_file".into(),
                            result: Some(prost_types::Value {
                                kind: Some(prost_types::value::Kind::StringValue(
                                    "fn main() {}".into(),
                                )),
                            }),
                            is_error: false,
                        }],
                    },
                )),
            },
        ];

        let history = convert_messages(&messages).unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].role, Role::User);
        match &history[1].content {
            ProjectedContent::Assistant {
                thinking, calls, ..
            } => {
                assert_eq!(thinking, "thinking");
                assert_eq!(calls.len(), 1);
                assert_eq!(calls[0].name, "read_file");
                assert_eq!(calls[0].arguments["path"], "src/main.rs");
            }
            other => panic!("assistant message lost its shape: {other:?}"),
        }
        match &history[2].content {
            ProjectedContent::ToolResult(result) => {
                assert_eq!(result.call_id, "call_1");
                assert_eq!(result.content, "fn main() {}");
                assert!(!result.is_error);
            }
            other => panic!("tool result lost its shape: {other:?}"),
        }
    }

    #[test]
    fn content_parts_keep_images_and_turn_files_into_text() {
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"png");
        let parts = ri::InferenceContentParts {
            parts: vec![
                ri::InferenceContentPart {
                    part: Some(ri::inference_content_part::Part::Text(
                        ri::InferenceTextPart {
                            text: "look".into(),
                        },
                    )),
                },
                ri::InferenceContentPart {
                    part: Some(ri::inference_content_part::Part::Image(
                        ri::InferenceImagePart {
                            data: encoded.clone(),
                            mime_type: "image/png".into(),
                        },
                    )),
                },
            ],
        };
        let contents = parts
            .parts
            .iter()
            .filter_map(part_content)
            .collect::<Vec<_>>();
        assert_eq!(contents.len(), 2);
        assert!(matches!(&contents[0], ContentPart::Text { text } if text == "look"));
        assert!(
            matches!(&contents[1], ContentPart::Image { mime_type, .. } if mime_type == "image/png")
        );
    }

    #[test]
    fn usage_is_reported_with_a_total_even_when_cursor_omits_one() {
        let part = usage_part(&Usage {
            input_tokens: Some(10),
            context_input_tokens: None,
            output_tokens: Some(4),
            total_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            reasoning_tokens: None,
        });
        let Some(ri::inference_stream_response::Response::Usage(usage)) = part.response else {
            panic!("usage part expected");
        };
        assert_eq!(usage.prompt_tokens, 10);
        assert_eq!(usage.completion_tokens, 4);
        assert_eq!(usage.total_tokens, Some(14));
    }

    #[test]
    fn parameters_apply_the_same_way_as_the_agent_path() {
        let mut spec = ModelSpec::new("test");
        apply_parameter(
            &mut spec,
            &ri::InferenceModelParameterValue {
                id: "effort".into(),
                value: "high".into(),
            },
        )
        .unwrap();
        apply_parameter(
            &mut spec,
            &ri::InferenceModelParameterValue {
                id: "fast".into(),
                value: "true".into(),
            },
        )
        .unwrap();
        apply_parameter(
            &mut spec,
            &ri::InferenceModelParameterValue {
                id: "context".into(),
                value: "200k".into(),
            },
        )
        .unwrap();
        assert_eq!(spec.reasoning.effort.as_deref(), Some("high"));
        assert!(spec.reasoning.enabled);
        assert!(matches!(spec.latency, crate::model::ModelLatency::Fast(_)));
        assert_eq!(spec.context_window_tokens, Some(200_000));
    }

    #[test]
    fn unknown_parameters_are_ignored_rather_than_failing_the_run() {
        let mut spec = ModelSpec::new("test");
        apply_parameter(
            &mut spec,
            &ri::InferenceModelParameterValue {
                id: "some_future_knob".into(),
                value: "whatever".into(),
            },
        )
        .unwrap();
        assert!(spec.reasoning.effort.is_none());
    }

    #[test]
    fn base64_images_are_decoded_and_raw_values_do_not_panic() {
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"png");
        assert_eq!(decode_base64(&encoded), b"png");
        assert_eq!(decode_base64("not base64!"), b"not base64!");
    }
}
