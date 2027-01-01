use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Status {
    InProgress,
    Completed,
    Declined,
    Failed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run<'a> {
    command: &'a str,
    cwd: &'a str,
    status: Status,
    aggregated_output: Option<&'a str>,
    exit_code: Option<i32>,
}

pub(super) fn project<'a>(turn: &str, item: &'a Value, done: bool) -> Option<Vec<Frame<'a>>> {
    let id = required(item, "id")?;
    let event = match required(item, "type")? {
        "commandExecution" => {
            let run = Run::deserialize(item).ok()?;
            let key = format!("{}:{turn}{}:{id}", turn.len(), id.len());
            let mut frames = vec![frame(
                turn,
                id,
                "call",
                Event::ToolCall {
                    tool_use_id: key.clone(),
                    tool_name: "Bash",
                    tool_input: Command {
                        command: run.command,
                        cwd: run.cwd,
                    },
                },
            )];
            if done {
                if matches!(run.status, Status::InProgress) {
                    return None;
                }
                let is_error = !matches!(run.status, Status::Completed)
                    || run.exit_code.is_some_and(|n| n != 0);
                frames.push(frame(
                    turn,
                    id,
                    "result",
                    Event::ToolResult {
                        tool_use_id: key,
                        result: text(run.aggregated_output.unwrap_or_default()),
                        is_error,
                    },
                ));
            }
            return Some(frames);
        }
        "agentMessage" => Event::Message {
            role: "assistant",
            content: text(item["text"].as_str()?),
            streaming: false,
        },
        "contextCompaction" => Event::ContextCompaction,
        "userMessage"
        | "hookPrompt"
        | "functionCallOutput"
        | "plan"
        | "reasoning"
        | "fileChange"
        | "mcpToolCall"
        | "dynamicToolCall"
        | "collabAgentToolCall"
        | "subAgentActivity"
        | "webSearch"
        | "imageView"
        | "sleep"
        | "imageGeneration"
        | "enteredReviewMode"
        | "exitedReviewMode" => Event::CodexItem { item },
        _ => return None,
    };
    Some(if done {
        vec![frame(turn, id, "item", event)]
    } else {
        Vec::new()
    })
}
