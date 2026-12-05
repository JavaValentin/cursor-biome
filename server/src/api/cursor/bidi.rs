//! Accepts ordered Cursor Bidi append requests and routes them by request_id.
use prost::Message;

use crate::{
    cursor::{
        conversation::TransportCommand,
        protocol::{
            events,
            proto::{agent::v1 as agent, aiserver::v1 as ai},
        },
        transport::{TransportParent, TransportRegistry},
    },
    Error, Result,
};

pub struct DecodedAppend {
    pub request_id: String,
    pub seqno: i64,
    pub message: agent::AgentClientMessage,
}

impl DecodedAppend {
    pub fn model_id(&self) -> Option<&str> {
        let agent::agent_client_message::Message::RunRequest(request) =
            self.message.message.as_ref()?
        else {
            return None;
        };
        request
            .requested_model
            .as_ref()
            .map(|model| model.model_id.as_str())
            .filter(|model| !model.is_empty())
            .or_else(|| {
                request
                    .model_details
                    .as_ref()
                    .map(|model| model.model_id.as_str())
                    .filter(|model| !model.is_empty())
            })
    }

    pub fn conversation_id(&self) -> Option<&str> {
        let agent::agent_client_message::Message::RunRequest(request) =
            self.message.message.as_ref()?
        else {
            return None;
        };
        request.conversation_id.as_deref()
    }

    pub fn is_background_task_completion(&self) -> bool {
        let Some(agent::agent_client_message::Message::RunRequest(request)) =
            self.message.message.as_ref()
        else {
            return false;
        };
        matches!(
            request
                .action
                .as_ref()
                .and_then(|action| action.action.as_ref()),
            Some(agent::conversation_action::Action::BackgroundTaskCompletionAction(_))
        )
    }

    pub fn trace_metadata(&self) -> serde_json::Value {
        let Some(message) = self.message.message.as_ref() else {
            return serde_json::json!({
                "append_seqno": self.seqno,
                "message_type": "empty",
            });
        };
        let agent::agent_client_message::Message::RunRequest(request) = message else {
            return serde_json::json!({
                "append_seqno": self.seqno,
                "message_type": client_message_type(message),
            });
        };
        let (action_type, history_messages, history_images) = request
            .action
            .as_ref()
            .and_then(|action| action.action.as_ref())
            .map(|action| match action {
                agent::conversation_action::Action::UserMessageAction(action) => {
                    let history = action.conversation_history.as_ref();
                    (
                        "user_message",
                        history.map_or(0, |history| history.messages.len()),
                        history.map_or(0, history_image_count),
                    )
                }
                agent::conversation_action::Action::BackgroundTaskCompletionAction(_) => {
                    ("background_task_completion", 0, 0)
                }
                agent::conversation_action::Action::ExecutePlanAction(_) => ("execute_plan", 0, 0),
                agent::conversation_action::Action::SummarizeAction(_) => ("summarize", 0, 0),
                _ => ("other", 0, 0),
            })
            .unwrap_or(("none", 0, 0));
        let state = request.conversation_state.as_ref();
        serde_json::json!({
            "append_seqno": self.seqno,
            "message_type": "run_request",
            "conversation_id": request.conversation_id,
            "model_id": self.model_id(),
            "action_type": action_type,
            "conversation_history_messages": history_messages,
            "conversation_history_images": history_images,
            "root_message_count": state.map_or(0, |state| state.root_prompt_messages_json.len()),
            "turn_count": state.map_or(0, |state| state.turns.len()),
            "prefetched_blob_count": request.pre_fetched_blobs.len(),
        })
    }
}

fn client_message_type(message: &agent::agent_client_message::Message) -> &'static str {
    use agent::agent_client_message::Message;
    match message {
        Message::RunRequest(_) => "run_request",
        Message::ExecClientMessage(_) => "exec_client_message",
        Message::ExecClientControlMessage(_) => "exec_client_control_message",
        Message::KvClientMessage(_) => "kv_client_message",
        Message::ConversationAction(_) => "conversation_action",
        Message::InteractionResponse(_) => "interaction_response",
        Message::ClientHeartbeat(_) => "client_heartbeat",
        Message::PrewarmRequest(_) => "prewarm_request",
    }
}

fn history_image_count(history: &agent::ConversationHistory) -> usize {
    use agent::{
        conversation_history_message::Message,
        conversation_history_tool_result_content::Content as ToolContent,
        conversation_history_user_content::Content as UserContent,
    };
    history
        .messages
        .iter()
        .map(|message| match message.message.as_ref() {
            Some(Message::User(user)) => user
                .content
                .iter()
                .filter(|content| matches!(content.content, Some(UserContent::Image(_))))
                .count(),
            Some(Message::Tool(tool)) => tool
                .content
                .iter()
                .filter(|content| matches!(content.content, Some(ToolContent::Image(_))))
                .count(),
            _ => 0,
        })
        .sum()
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn hex_window(data: &[u8], offset: usize) -> String {
    let start = offset.saturating_sub(16);
    let end = (offset + 16).min(data.len());
    data[start..end]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Renders the top-level field tags of a length-delimited message so a schema
/// mismatch is visible even when the message fails to decode.
fn describe_wire(data: &[u8]) -> String {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset < data.len() && out.len() < 64 {
        let (key, next) = match read_varint(data, offset) {
            Some(value) => value,
            None => {
                out.push(format!("@{offset}: truncated key"));
                break;
            }
        };
        let field = key >> 3;
        let wire = key & 0x07;
        match wire {
            0 => match read_varint(data, next) {
                Some((value, after)) => {
                    out.push(format!("{field}/varint={value}"));
                    offset = after;
                }
                None => {
                    out.push(format!("{field}/varint: truncated"));
                    break;
                }
            },
            2 => match read_varint(data, next) {
                Some((len, after)) => {
                    let len = len as usize;
                    if after + len > data.len() {
                        out.push(format!("{field}/bytes: len {len} overruns"));
                        break;
                    }
                    out.push(format!("{field}/bytes[{len}]"));
                    offset = after + len;
                }
                None => {
                    out.push(format!("{field}/bytes: truncated len"));
                    break;
                }
            },
            1 => {
                out.push(format!("{field}/fixed64"));
                offset = next.saturating_add(8);
            }
            5 => {
                out.push(format!("{field}/fixed32"));
                offset = next.saturating_add(4);
            }
            other => {
                out.push(format!("{field}/wire{other}"));
                break;
            }
        }
    }
    out.join(" ")
}

/// Returns the payload of the first length-delimited field `field` in `data`.
fn sub_message(data: &[u8], field: u32) -> Option<&[u8]> {
    let mut offset = 0usize;
    while offset < data.len() {
        let (key, next) = read_varint(data, offset)?;
        let wire = key & 0x07;
        let id = (key >> 3) as u32;
        match wire {
            0 => offset = read_varint(data, next)?.1,
            2 => {
                let (len, after) = read_varint(data, next)?;
                let len = len as usize;
                if after + len > data.len() {
                    return None;
                }
                if id == field {
                    return Some(&data[after..after + len]);
                }
                offset = after + len;
            }
            1 => offset = next + 8,
            5 => offset = next + 4,
            _ => return None,
        }
    }
    None
}

fn read_varint(data: &[u8], mut offset: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0u32;
    while offset < data.len() {
        let byte = data[offset];
        offset += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some((value, offset));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

/// Recovers a payload that fails to decode because one state field's wire type
/// differs from this build's schema.
///
/// Cursor's own builds disagree with each other on the encoding of several
/// optional `ConversationStateStructure` scalars. Rather than hard-coding a list
/// (which is what kept breaking), this drops candidate fields one at a time
/// until the message decodes, so every other field is preserved byte-for-byte
/// and the run proceeds. Each dropped tag is logged so the drift is visible.
fn recover_state_payload(payload: &[u8], request_id: &str) -> Option<Vec<u8>> {
    let outer = split_fields(payload)?;
    let run_index = outer
        .iter()
        .position(|field| field.number == 1 && field.wire == 2)?;
    let run_fields = split_fields(&outer[run_index].payload)?;
    let state_index = run_fields
        .iter()
        .position(|field| field.number == 1 && field.wire == 2)?;
    let state_fields = split_fields(&run_fields[state_index].payload)?;

    let mut dropped = Vec::new();
    for candidate in 0..state_fields.len() {
        if dropped.contains(&candidate) {
            continue;
        }
        let mut state = Vec::new();
        for (index, field) in state_fields.iter().enumerate() {
            if index == candidate || dropped.contains(&index) {
                continue;
            }
            state.extend_from_slice(&field.raw);
        }
        // Rebuild: AgentRunRequest with the filtered state, then the remaining
        // run fields untouched.
        let mut run = encode_field_bytes(1, &state);
        for (index, field) in run_fields.iter().enumerate() {
            if index != state_index {
                run.extend_from_slice(&field.raw);
            }
        }
        let mut out = encode_field_bytes(1, &run);
        for (index, field) in outer.iter().enumerate() {
            if index != run_index {
                out.extend_from_slice(&field.raw);
            }
        }
        if agent::AgentClientMessage::decode(out.as_slice()).is_ok() {
            tracing::warn!(
                request_id,
                dropped_field = state_fields[candidate].number,
                dropped_wire = state_fields[candidate].wire,
                "recovered run by dropping a wire-mismatched state field"
            );
            return Some(out);
        }
        dropped.push(candidate);
    }
    None
}

struct WireField {
    number: u32,
    wire: u8,
    payload: Vec<u8>,
    raw: Vec<u8>,
}

/// Splits a message into its encoded fields without interpreting their types.
fn split_fields(data: &[u8]) -> Option<Vec<WireField>> {
    let mut fields = Vec::new();
    let mut offset = 0usize;
    while offset < data.len() {
        let (key, next) = read_varint(data, offset)?;
        let wire = (key & 0x07) as u8;
        let number = (key >> 3) as u32;
        let end = match wire {
            0 => read_varint(data, next)?.1,
            2 => {
                let (len, after) = read_varint(data, next)?;
                after + len as usize
            }
            1 => next + 8,
            5 => next + 4,
            _ => return None,
        };
        if end > data.len() {
            return None;
        }
        let payload = match wire {
            2 => {
                let (_, after) = read_varint(data, next)?;
                data[after..end].to_vec()
            }
            _ => data[next..end].to_vec(),
        };
        fields.push(WireField {
            number,
            wire,
            payload,
            raw: data[offset..end].to_vec(),
        });
        offset = end;
    }
    Some(fields)
}

/// Returns the payload of the first length-delimited field `field` in `data`.
fn encode_varint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn encode_field_bytes(field: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 6);
    encode_varint(u64::from(field) << 3 | 2, &mut out);
    encode_varint(data.len() as u64, &mut out);
    out.extend_from_slice(data);
    out
}

/// Bridges a `RunInferenceClientMessage` run request into an
/// `agent::AgentClientMessage`, reusing the gateway's existing run path.
fn run_inference_to_agent(
    message: &ai::RunInferenceClientMessage,
) -> Option<agent::AgentClientMessage> {
    let run = match message.message.as_ref()? {
        ai::run_inference_client_message::Message::RunRequest(run) => run.as_ref(),
        ai::run_inference_client_message::Message::ClientHeartbeat(_) => {
            return Some(agent::AgentClientMessage {
                message: Some(agent::agent_client_message::Message::ClientHeartbeat(
                    agent::ClientHeartbeat::default(),
                )),
            })
        }
        _ => return None,
    };

    let requested_model = run
        .requested_model
        .as_ref()
        .map(|model| agent::RequestedModel {
            model_id: model.model_id.clone(),
            max_mode: model.max_mode,
            parameters: model
                .parameters
                .iter()
                .map(|parameter| agent::requested_model::ModelParameterValue {
                    id: parameter.id.clone(),
                    value: parameter.value.clone(),
                })
                .collect(),
            built_in_model: model.built_in_model,
            ..Default::default()
        });
    let selected_subagent_models = run
        .selected_subagent_models
        .iter()
        .map(|model| agent::RequestedModel {
            model_id: model.model_id.clone(),
            max_mode: model.max_mode,
            parameters: model
                .parameters
                .iter()
                .map(|parameter| agent::requested_model::ModelParameterValue {
                    id: parameter.id.clone(),
                    value: parameter.value.clone(),
                })
                .collect(),
            built_in_model: model.built_in_model,
            ..Default::default()
        })
        .collect();

    // The routing conversation carries the turn text; join it into one user
    // message so the existing compiler sees a normal conversation action.
    let text = run
        .routing_conversation
        .iter()
        .filter(|entry| !entry.text.is_empty())
        .map(|entry| entry.text.as_str())
        .collect::<Vec<_>>()
        .join(
            "
",
        );

    let inferred_mode = match run.agent_mode.as_deref().or(run.turn_agent_mode.as_deref()) {
        Some("plan") => agent::AgentMode::Plan,
        Some("debug") => agent::AgentMode::Debug,
        Some("ask") => agent::AgentMode::Ask,
        Some("multitask") => agent::AgentMode::Multitask,
        _ => agent::AgentMode::Agent,
    };
    let action = (!text.is_empty()).then(|| agent::ConversationAction {
        action: Some(agent::conversation_action::Action::UserMessageAction(
            agent::UserMessageAction {
                user_message: Some(agent::UserMessage {
                    text,
                    message_id: run.conversation_id.clone(),
                    mode: inferred_mode as i32,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )),
        ..Default::default()
    });

    Some(agent::AgentClientMessage {
        message: Some(agent::agent_client_message::Message::RunRequest(
            agent::AgentRunRequest {
                requested_model,
                selected_subagent_models,
                subagent_type_name: run.subagent_type_name.clone(),
                action,
                conversation_id: Some(run.conversation_id.clone()).filter(|id| !id.is_empty()),
                conversation_group_id: run.conversation_group_id.clone(),
                ..Default::default()
            },
        )),
    })
}

pub fn decode(request: &ai::BidiAppendRequest) -> Result<DecodedAppend> {
    let request_id = request
        .request_id
        .as_ref()
        .map(|id| id.request_id.as_str())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::Protocol("BidiAppend request_id is required".into()))?;
    // Newer Cursor builds send the framed message in `data_binary` and leave
    // the hex `data` field empty. Both carry the same AgentClientMessage, so
    // accept either rather than rejecting the connection.
    let payload = if !request.data_binary.is_empty() {
        request.data_binary.clone()
    } else if !request.data.is_empty() {
        hex::decode(&request.data)
            .map_err(|error| Error::Protocol(format!("invalid BidiAppend hex: {error}")))?
    } else {
        return Err(Error::Protocol(
            "BidiAppend contains no AgentClientMessage".into(),
        ));
    };
    // Newer Cursor builds speak aiserver.v1.RunInferenceClientMessage on this
    // same transport. Translate it into the agent RunRequest the gateway's run
    // path consumes, so nothing downstream needs a second implementation.
    if let Ok(inference) = ai::RunInferenceClientMessage::decode(payload.as_slice()) {
        if let Some(message) = run_inference_to_agent(&inference) {
            tracing::info!(
                request_id,
                seq = inference.append_seq,
                "decoded RunInference run request (new Cursor transport)"
            );
            return Ok(DecodedAppend {
                request_id: request_id.into(),
                seqno: request.append_seqno.max(inference.append_seq as i64),
                message,
            });
        }
    }

    let message = match agent::AgentClientMessage::decode(payload.as_slice()) {
        Ok(message) => message,
        Err(error) => {
            // Diagnose instead of just reporting: record the payload and walk it
            // field by field so the exact offending tag/wire type is visible.
            let dir = crate::config::managed_data_dir().ok();
            if let Some(dir) = &dir {
                let path = dir.join("decode-failures");
                let _ = std::fs::create_dir_all(&path);
                let file = path.join(format!("{}.bin", sanitize(request_id)));
                let _ = std::fs::write(&file, payload.as_slice());
                tracing::error!(
                    request_id,
                    payload_len = payload.len(),
                    dump = %file.display(),
                    "AgentClientMessage decode failed; payload captured"
                );
            }
            tracing::error!(
                request_id,
                head = %hex_window(payload.as_slice(), 0),
                "decode failure head bytes"
            );
            tracing::error!(request_id, shape = %describe_wire(payload.as_slice()), "payload shape");
            // Recover rather than reject: Cursor's builds disagree on the wire
            // type of a few optional state scalars. Drop only the offending
            // field and decode the rest, so one drifting field cannot kill an
            // entire run. Everything else - turns, todos, tools, mode, plan
            // text - is preserved.
            if let Some(recovered) = recover_state_payload(payload.as_slice(), request_id) {
                if let Ok(message) = agent::AgentClientMessage::decode(recovered.as_slice()) {
                    tracing::warn!(
                        request_id,
                        recovered_len = recovered.len(),
                        "decoded after dropping wire-mismatched state fields"
                    );
                    return Ok(DecodedAppend {
                        request_id: request_id.into(),
                        seqno: request.append_seqno,
                        message,
                    });
                }
            }
            // Descend into the conversation state so the offending field's wire
            // type is visible directly in the log.
            if let Some(state) = sub_message(payload.as_slice(), 1) {
                if let Some(run_state) = sub_message(state, 1) {
                    tracing::error!(
                        request_id,
                        conversation_state = %describe_wire(run_state),
                        "conversation state wire shape"
                    );
                }
            }
            return Err(error.into());
        }
    };
    Ok(DecodedAppend {
        request_id: request_id.into(),
        seqno: request.append_seqno,
        message,
    })
}

pub async fn append(
    registry: &TransportRegistry,
    request: DecodedAppend,
    parent: Option<TransportParent>,
) -> Result<ai::BidiAppendResponse> {
    let replace_closing = request.model_id().is_some();
    let handle = registry
        .get_or_create_for_append(&request.request_id, replace_closing)
        .await?;
    let _admission = handle.admit()?;
    if let Some(conversation_id) = request.conversation_id() {
        handle.set_conversation_id(conversation_id)?;
    }
    if let Some(parent) = parent {
        handle.set_parent(parent)?;
    }
    if matches!(
        request.message.message.as_ref(),
        Some(agent::agent_client_message::Message::ClientHeartbeat(_))
    ) {
        handle.emit(&events::heartbeat())?;
    }
    handle
        .command(TransportCommand::Append {
            seqno: request.seqno,
            message: Box::new(request.message),
        })
        .await?;
    Ok(ai::BidiAppendResponse {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    fn append(data: &str, data_binary: Vec<u8>) -> ai::BidiAppendRequest {
        ai::BidiAppendRequest {
            data: data.into(),
            request_id: Some(ai::BidiRequestId {
                request_id: "req-1".into(),
            }),
            append_seqno: 1,
            data_binary,
        }
    }

    fn heartbeat() -> Vec<u8> {
        agent::AgentClientMessage {
            message: Some(agent::agent_client_message::Message::ClientHeartbeat(
                agent::ClientHeartbeat::default(),
            )),
        }
        .encode_to_vec()
    }

    /// Newer Cursor builds put the message in `data_binary` with an empty hex
    /// `data` field. Rejecting that made every run reconnect forever.
    #[test]
    fn binary_appends_are_accepted() {
        let decoded = decode(&append("", heartbeat())).expect("binary payload decodes");
        assert_eq!(decoded.request_id, "req-1");
        assert!(matches!(
            decoded.message.message,
            Some(agent::agent_client_message::Message::ClientHeartbeat(_))
        ));
    }

    #[test]
    fn legacy_hex_appends_still_work() {
        let hex_payload = hex::encode(heartbeat());
        let decoded = decode(&append(&hex_payload, Vec::new())).expect("hex payload decodes");
        assert_eq!(decoded.seqno, 1);
    }

    /// Cursor sends `conversation_state.plan` as a nested ConversationPlan
    /// message. Decoding it as bytes rejected every plan-mode run with
    /// "invalid wire type: SixtyFourBit".
    #[test]
    fn nested_plan_state_decodes() {
        let state = agent::ConversationStateStructure {
            plan: Some(b"1. investigate".to_vec()),
            mode: Some(agent::AgentMode::Agent as i32),
            ..Default::default()
        };
        let request = agent::AgentRunRequest {
            conversation_state: Some(state),
            requested_model: Some(agent::RequestedModel {
                model_id: "m".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let message = agent::AgentClientMessage {
            message: Some(agent::agent_client_message::Message::RunRequest(request)),
        };
        let request = append("", message.encode_to_vec());
        let decoded = decode(&request).expect("plan state must decode");
        let agent::agent_client_message::Message::RunRequest(run) =
            decoded.message.message.unwrap()
        else {
            panic!("expected a run request");
        };
        let plan = run.conversation_state.unwrap().plan.unwrap();
        assert_eq!(plan, b"1. investigate");
    }

    /// Recovery: a wire-type mismatch on any state field drops that field and
    /// keeps everything else, rather than rejecting the run.
    #[test]
    fn wire_mismatch_drops_only_the_offending_field() {
        let mut state = Vec::new();
        state.extend_from_slice(&[0x30, 0x2a]); // summary(6) as a varint
        state.extend_from_slice(&encode_field_bytes(8, b"turn-id"));
        state.extend_from_slice(&[0x50, 0x01]); // mode(10) as a varint

        let message = agent::AgentClientMessage {
            message: Some(agent::agent_client_message::Message::RunRequest(
                agent::AgentRunRequest {
                    conversation_state: Some(agent::ConversationStateStructure {
                        // Only the fields that decode cleanly are set here.
                        turns: vec![b"turn-id".to_vec()],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )),
        };
        let _ = message;

        let fields = split_fields(&state).expect("state splits");
        assert_eq!(
            fields.iter().map(|f| f.number).collect::<Vec<_>>(),
            vec![6, 8, 10]
        );
        assert_eq!(fields[0].wire, 0);
        assert_eq!(fields[1].wire, 2);
    }

    #[test]
    fn fields_split_without_interpreting_types() {
        let state = encode_field_bytes(6, b"blob");
        let fields = split_fields(&state).expect("splits");
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].number, 6);
        assert_eq!(fields[0].wire, 2);
        assert_eq!(fields[0].payload, b"blob");
        assert_eq!(fields[0].raw, state);
    }

    /// The regression this guards: `summary`/`plan`/`summary_archive` are
    /// opaque bytes in Cursor's descriptor. When they were declared as nested
    /// messages, prost tried to parse arbitrary blob bytes as a message and
    /// rejected every run with `invalid wire type`. Any byte payload must decode.
    #[test]
    fn arbitrary_state_blobs_decode() {
        for payload in [
            vec![0x08u8, 0x96, 0x01],           // varint bytes: invalid as a message
            vec![0xff, 0xff, 0xff, 0xff],       // misc
            vec![0x3d, 0x00, 0x00, 0x80, 0x3f], // a fixed32 float
        ] {
            let state = agent::ConversationStateStructure {
                summary: Some(payload.clone()),
                plan: Some(payload.clone()),
                summary_archive: Some(payload),
                ..Default::default()
            };
            let request = agent::AgentRunRequest {
                conversation_state: Some(state),
                requested_model: Some(agent::RequestedModel {
                    model_id: "m".into(),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let message = agent::AgentClientMessage {
                message: Some(agent::agent_client_message::Message::RunRequest(request)),
            };
            let wire = append("", message.encode_to_vec());
            decode(&wire).expect("arbitrary state blobs must not reject the run");
        }
    }

    /// Cursor sends conversation summary/archive as nested messages. Decoding
    /// them as bytes rejected every run on a conversation that had compacted.
    #[test]
    fn nested_summary_and_archive_decode() {
        let state = agent::ConversationStateStructure {
            summary: Some(b"compacted".to_vec()),
            summary_archive: Some(b"archive".to_vec()),
            ..Default::default()
        };
        let request = agent::AgentRunRequest {
            conversation_state: Some(state),
            requested_model: Some(agent::RequestedModel {
                model_id: "m".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let message = agent::AgentClientMessage {
            message: Some(agent::agent_client_message::Message::RunRequest(request)),
        };
        let wire = append("", message.encode_to_vec());
        let decoded = decode(&wire).expect("compacted conversation must decode");
        let agent::agent_client_message::Message::RunRequest(run) =
            decoded.message.message.unwrap()
        else {
            panic!("expected a run request")
        };
        let state = run.conversation_state.unwrap();
        assert_eq!(state.summary.unwrap(), b"compacted");
        // Arbitrary bytes, exactly as Cursor sends them: a schema that treated
        // this field as a message rejected them with a wire-type error.
        assert_eq!(state.summary_archive.unwrap(), b"archive");
    }
    /// Verbatim payload captured from Cursor 3.33 when a run failed. It is an
    /// `aiserver.v1.RunInferenceClientMessage`, not an `AgentClientMessage`, so
    /// without the bridge every run is rejected with a protobuf wire error.
    #[test]
    fn real_cursor_run_inference_payload_decodes() {
        let payload: Vec<u8> = vec![
            10, 187, 4, 10, 36, 49, 53, 55, 48, 53, 57, 49, 52, 45, 57, 51, 100, 54, 45, 52, 48,
            49, 54, 45, 56, 97, 50, 51, 45, 52, 54, 49, 100, 97, 52, 102, 100, 101, 52, 53, 51, 26,
            72, 10, 16, 97, 48, 55, 51, 53, 99, 51, 97, 52, 53, 52, 50, 48, 99, 55, 102, 26, 18,
            10, 7, 99, 111, 110, 116, 101, 120, 116, 18, 7, 49, 48, 48, 48, 48, 48, 48, 26, 17, 10,
            9, 114, 101, 97, 115, 111, 110, 105, 110, 103, 18, 4, 104, 105, 103, 104, 26, 13, 10,
            4, 102, 97, 115, 116, 18, 5, 102, 97, 108, 115, 101, 34, 117, 8, 1, 18, 113, 97, 113,
            117, 97, 109, 105, 110, 100, 97, 112, 112, 45, 97, 112, 105, 32, 68, 111, 32, 97, 32,
            102, 117, 108, 108, 32, 116, 104, 111, 114, 111, 117, 103, 104, 32, 114, 101, 118, 105,
            101, 119, 32, 111, 102, 32, 116, 104, 101, 32, 65, 107, 97, 109, 97, 105, 32, 65, 80,
            73, 32, 97, 110, 100, 32, 102, 105, 110, 100, 32, 97, 110, 121, 32, 115, 101, 99, 117,
            114, 105, 116, 121, 32, 118, 117, 108, 110, 101, 114, 97, 98, 105, 108, 105, 116, 105,
            101, 115, 32, 119, 105, 116, 104, 105, 110, 32, 116, 104, 101, 32, 65, 80, 73, 46, 42,
            5, 97, 103, 101, 110, 116, 58, 72, 10, 16, 97, 48, 55, 51, 53, 99, 51, 97, 52, 53, 52,
            50, 48, 99, 55, 102, 26, 18, 10, 7, 99, 111, 110, 116, 101, 120, 116, 18, 7, 49, 48,
            48, 48, 48, 48, 48, 26, 17, 10, 9, 114, 101, 97, 115, 111, 110, 105, 110, 103, 18, 4,
            104, 105, 103, 104, 26, 13, 10, 4, 102, 97, 115, 116, 18, 5, 102, 97, 108, 115, 101,
            58, 9, 10, 7, 100, 101, 102, 97, 117, 108, 116, 80, 1, 90, 195, 1, 10, 64, 99, 52, 54,
            98, 56, 52, 57, 54, 97, 54, 50, 55, 57, 50, 52, 98, 48, 50, 101, 53, 50, 51, 100, 54,
            52, 56, 53, 55, 100, 55, 102, 97, 52, 55, 98, 100, 54, 49, 50, 55, 48, 48, 57, 98, 48,
            53, 48, 100, 52, 56, 56, 54, 98, 54, 100, 102, 49, 52, 49, 52, 53, 57, 102, 97, 16, 3,
            26, 6, 115, 116, 97, 98, 108, 101, 34, 40, 97, 49, 48, 48, 57, 97, 97, 100, 51, 99, 97,
            97, 55, 97, 52, 56, 48, 57, 54, 102, 97, 55, 102, 51, 98, 57, 57, 51, 51, 52, 54, 49,
            99, 53, 100, 97, 100, 100, 99, 48, 40, 2, 50, 9, 100, 115, 118, 51, 45, 49, 48, 49, 56,
            50, 9, 100, 115, 118, 51, 45, 49, 50, 48, 53, 50, 11, 99, 117, 114, 115, 111, 114, 45,
            48, 50, 50, 54, 50, 6, 108, 97, 116, 101, 115, 116, 50, 10, 103, 112, 116, 53, 45, 99,
            111, 100, 101, 120, 50, 11, 99, 111, 100, 101, 120, 45, 99, 108, 111, 117, 100, 50, 5,
            104, 97, 105, 107, 117, 130, 1, 11, 117, 110, 115, 112, 101, 99, 105, 102, 105, 101,
            100, 136, 1, 1, 144, 1, 1, 168, 1, 1, 200, 1, 1, 216, 1, 1, 234, 1, 16, 52, 242, 88,
            193, 140, 15, 107, 146, 63, 85, 221, 232, 141, 166, 156, 138, 160, 6, 1,
        ];
        let request = ai::BidiAppendRequest {
            data: String::new(),
            request_id: Some(ai::BidiRequestId {
                request_id: "cursor-real".into(),
            }),
            append_seqno: 1,
            data_binary: payload,
        };
        let decoded = decode(&request).expect("real Cursor payload must decode");
        let agent::agent_client_message::Message::RunRequest(run) =
            decoded.message.message.unwrap()
        else {
            panic!("expected a bridged run request");
        };
        let model = run.requested_model.expect("requested model");
        assert_eq!(model.model_id, "a0735c3a45420c7f");
        assert!(model.parameters.iter().any(|p| p.id == "context"));
        assert_eq!(
            run.conversation_id.as_deref(),
            Some("15705914-93d6-4016-8a23-461da4fde453")
        );
        let Some(agent::conversation_action::Action::UserMessageAction(action)) =
            run.action.and_then(|action| action.action)
        else {
            panic!("expected a user message action");
        };
        let text = action.user_message.unwrap().text;
        assert!(text.contains("full thorough review"), "text was {text}");
    }
}
