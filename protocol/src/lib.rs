//! Stream projection. A device owns thread/item identities, never a platform session ID.
mod commands;
mod item;
mod reply;
pub use commands::*;
pub use reply::{attach_reply, project_reply};
pub const VERSION: &str = "1.0.0";
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum Event<'a> {
    Message {
        role: &'static str,
        content: [Text<'a>; 1],
        streaming: bool,
    },
    ToolCall {
        tool_use_id: String,
        tool_name: &'static str,
        tool_input: Command<'a>,
    },
    ToolResult {
        tool_use_id: String,
        result: [Text<'a>; 1],
        is_error: bool,
    },
    TurnStarted,
    Complete {
        result: Empty,
    },
    SessionAborted,
    AgentError {
        result: Failure<'a>,
    },
    ContextCompaction,
    CodexItem {
        item: &'a Value,
    },
    CodexRequest {
        request: &'a Value,
    },
}
#[derive(Serialize)]
struct Command<'a> {
    command: &'a str,
    cwd: &'a str,
}
#[derive(Serialize)]
struct Empty {}
#[derive(Serialize)]
struct Failure<'a> {
    error: Reason<'a>,
}
#[derive(Serialize)]
struct Reason<'a> {
    code: &'static str,
    message: &'a str,
}
#[derive(Serialize)]
struct Text<'a> {
    r#type: &'static str,
    text: std::borrow::Cow<'a, str>,
}
fn text<'a>(s: impl Into<std::borrow::Cow<'a, str>>) -> [Text<'a>; 1] {
    [Text {
        r#type: "text",
        text: s.into(),
    }]
}
fn failure(message: &str) -> Event<'_> {
    Event::AgentError {
        result: Failure {
            error: Reason {
                code: "AGENT_EXECUTION_FAILED",
                message,
            },
        },
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame<'a> {
    message_id: String,
    #[serde(flatten)]
    event: Event<'a>,
}

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Output<'a> {
    Events {
        thread_id: &'a str,
        frames: Vec<Frame<'a>>,
    },
    GlobalWarning {
        message: &'a str,
    },
    Metadata,
    Invalid,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Execution<'a> {
    contract_version: &'static str,
    source_id: &'a str,
    #[serde(flatten)]
    output: Output<'a>,
}

pub fn project<'a>(method: &str, params: &'a Value, source_id: &'a str) -> Execution<'a> {
    Execution {
        contract_version: VERSION,
        source_id,
        output: decode(method, params, source_id).unwrap_or(Output::Invalid),
    }
}

fn required<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn frame<'a>(turn: &str, item: &str, suffix: &str, event: Event<'a>) -> Frame<'a> {
    // Preserve historical archive identities across stream reconnects and history imports.
    let message_id = format!(
        "5:codex{}:{turn}{}:{item}{}:{suffix}",
        turn.len(),
        item.len(),
        suffix.len()
    );
    Frame { message_id, event }
}

fn decode<'a>(method: &str, p: &'a Value, cursor: &str) -> Option<Output<'a>> {
    if !p.is_object() {
        return None;
    }
    if metadata(method) {
        return Some(Output::Metadata);
    }
    if matches!(method, "warning" | "guardianWarning") {
        let message = required(p, "message")?.trim();
        if message.is_empty() {
            return None;
        }
        if method == "warning" && p["threadId"].is_null() {
            return Some(Output::GlobalWarning { message });
        }
        let label = if method == "warning" {
            "Codex 警告"
        } else {
            "Codex 审批警告"
        };
        return Some(Output::Events {
            thread_id: required(p, "threadId")?,
            frames: vec![Frame {
                message_id: format!("codex-warning:{}:{cursor}", cursor.len()),
                event: Event::Message {
                    role: "assistant",
                    content: text(format!("[{label}] {message}")),
                    streaming: false,
                },
            }],
        });
    }
    let thread_id = required(p, "threadId")?;
    let frames = match method {
        "turn/started" | "turn/completed" => {
            let t = p.get("turn")?;
            let id = required(t, "id")?;
            let (kind, event) = match (method, required(t, "status")?) {
                ("turn/started", "inProgress") => ("started", Event::TurnStarted),
                ("turn/completed", "completed") => {
                    ("terminal", Event::Complete { result: Empty {} })
                }
                ("turn/completed", "interrupted") => ("terminal", Event::SessionAborted),
                ("turn/completed", "failed") => {
                    let message = if t["error"].is_null() {
                        "Codex execution failed"
                    } else {
                        t["error"]["message"].as_str()?
                    };
                    ("terminal", failure(message))
                }
                _ => return None,
            };
            vec![frame(id, id, kind, event)]
        }
        _ => turn_frames(method, p, cursor, required(p, "turnId")?)?,
    };
    Some(Output::Events { thread_id, frames })
}

fn turn_frames<'a>(method: &str, p: &'a Value, cursor: &str, turn: &str) -> Option<Vec<Frame<'a>>> {
    let single = match method {
        "item/started" | "item/completed" => {
            return item::project(turn, p.get("item")?, method == "item/completed")
        }
        "item/agentMessage/delta" => {
            required(p, "itemId")?;
            frame(
                turn,
                cursor,
                "delta",
                Event::Message {
                    role: "assistant",
                    content: text(p["delta"].as_str()?),
                    streaming: true,
                },
            )
        }
        "connector/serverRequest" => {
            required(p, "method")?;
            p.get("requestId")?;
            p.get("params")?;
            frame(turn, cursor, "request", Event::CodexRequest { request: p })
        }
        "error" => {
            let message = p["error"]["message"].as_str()?;
            if p["willRetry"].as_bool()? {
                return Some(Vec::new());
            }
            frame(turn, turn, "terminal", failure(message))
        }
        _ => return None,
    };
    Some(vec![single])
}

fn metadata(method: &str) -> bool {
    matches!(
        method,
        "account/login/completed"
            | "account/rateLimits/updated"
            | "account/updated"
            | "app/list/updated"
            | "autoApprovalReview/strictReviewRequired"
            | "command/exec/outputDelta"
            | "configWarning"
            | "connector/threadTurnsListFallback"
            | "deprecationNotice"
            | "externalAgentConfig/import/completed"
            | "externalAgentConfig/import/progress"
            | "fs/changed"
            | "fuzzyFileSearch/sessionCompleted"
            | "fuzzyFileSearch/sessionUpdated"
            | "hook/completed"
            | "hook/started"
            | "item/autoApprovalReview/completed"
            | "item/autoApprovalReview/started"
            | "item/commandExecution/outputDelta"
            | "item/commandExecution/terminalInteraction"
            | "item/fileChange/outputDelta"
            | "item/fileChange/patchUpdated"
            | "item/mcpToolCall/progress"
            | "item/plan/delta"
            | "item/reasoning/summaryPartAdded"
            | "item/reasoning/summaryTextDelta"
            | "item/reasoning/textDelta"
            | "mcpServer/event/stream/notification"
            | "mcpServer/oauthLogin/completed"
            | "mcpServer/startupStatus/updated"
            | "model/rerouted"
            | "model/safetyBuffering/updated"
            | "model/verification"
            | "modelProvider/authRecoveryCompleted"
            | "modelProvider/authRecoveryStarted"
            | "process/exited"
            | "process/outputDelta"
            | "project/changed"
            | "remoteControl/status/changed"
            | "serverRequest/resolved"
            | "skills/changed"
            | "thread/archived"
            | "thread/closed"
            | "thread/compacted"
            | "thread/deleted"
            | "thread/environment/connected"
            | "thread/environment/disconnected"
            | "thread/goal/cleared"
            | "thread/goal/updated"
            | "thread/name/updated"
            | "thread/project/updated"
            | "thread/queue/changed"
            | "thread/reverted"
            | "thread/settings/updated"
            | "thread/started"
            | "thread/status/changed"
            | "thread/tokenUsage/updated"
            | "thread/unarchived"
            | "turn/diff/updated"
            | "turn/moderationMetadata"
            | "turn/plan/updated"
            | "windows/worldWritableWarning"
            | "windowsSandbox/setupCompleted"
    )
}

/// Public device protocol contracts. No installation or session identities.
pub const EVENT_NAME: &str = "codexNotification";
pub const PROTOCOL: &str = "codex-app-server";

/// Source metadata used for independent verification even on versioned frames.
pub fn source_thread(payload: &Value) -> Option<&str> {
    payload.pointer("/params/threadId").and_then(Value::as_str)
}

/// Adapter for pre-projection device streams and recorded notifications.
/// Never reinterpret a present projection, including null or invalid ones.
pub fn legacy_notification(payload: &Value, source_id: &str) -> Result<Value, &'static str> {
    if payload.get("execution").is_some() || source_id.is_empty() {
        return Err("expected an unversioned device notification");
    }
    let method = required(payload, "method").ok_or("missing notification method")?;
    let params = payload
        .get("params")
        .ok_or("missing notification parameters")?;
    let execution = project(method, params, source_id);
    if matches!(execution.output, Output::Invalid) {
        return Err("invalid notification");
    }
    serde_json::to_value(execution).map_err(|_| "invalid execution event")
}

/// Distinguish an archived user entry from opaque assistant/tool metadata.
/// This is a display role, never a claim about the authenticated sender.
pub fn retained_role(item: &Value) -> &'static str {
    if item["type"] == "userMessage" {
        "user"
    } else {
        "assistant"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn terminal_warning_and_progress_are_distinct() {
        let map = |method: &str, p: Value| json!(project(method, &p, "s:4"));
        for (status, kind) in [
            ("interrupted", "session-aborted"),
            ("failed", "agent-error"),
            ("completed", "complete"),
        ] {
            let v = map(
                "turn/completed",
                json!({"threadId":"t","turn":{"id":"r","status":status}}),
            );
            assert_eq!(v["frames"][0]["type"], kind);
        }
        assert_eq!(
            map("warning", json!({"message":"global"}))["kind"],
            "globalWarning"
        );
        assert_eq!(map("thread/status/changed", json!({}))["kind"], "metadata");
        assert_eq!(map("unknown", json!({}))["kind"], "invalid");
        assert_eq!(
            map(
                "error",
                json!({"threadId":"t","turnId":"r","willRetry":true,"error":{"message":"retry"}})
            )["frames"],
            json!([])
        );
        let delta = map(
            "item/agentMessage/delta",
            json!({"threadId":"t","turnId":"r","itemId":"i","delta":"a"}),
        );
        assert_eq!(delta["frames"][0]["streaming"], true);
    }
}
