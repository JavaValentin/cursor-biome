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
    Ok(DecodedAppend {
        request_id: request_id.into(),
        seqno: request.append_seqno,
        message: agent::AgentClientMessage::decode(payload.as_slice())?,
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
}
