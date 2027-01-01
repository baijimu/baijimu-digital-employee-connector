//! Projections are made after the device resolves the actual thread directory.
//! The original result remains available to existing interactive clients.
use crate::{item, required, VERSION};
use serde::Deserialize;
use serde_json::{json, Value};

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum TurnState {
    InProgress,
    Completed,
    Failed,
    Interrupted,
}

/// Worker reads must never borrow an answer from a later turn or a tool.
/// A turn without an answer is invalid only when selected by the caller.
fn outcome(turn: &Value) -> Value {
    let mut status = match TurnState::deserialize(&turn["status"]) {
        Ok(TurnState::InProgress) => json!({"status":"PENDING"}),
        Ok(TurnState::Interrupted) => json!({"status":"CANCELLED"}),
        Ok(TurnState::Failed) => json!({"status":"FAILED"}),
        Ok(TurnState::Completed) => {
            let answer = turn["items"]
                .as_array()
                .and_then(|items| items.iter().rev().find(|v| v["type"] == "agentMessage"))
                .and_then(|v| v["text"].as_str());
            match answer {
                Some(text) => json!({"status":"SUCCEEDED","content":text}),
                None => json!({"status":"INVALID"}),
            }
        }
        Err(_) => json!({"status":"INVALID"}),
    };
    status["turnId"] = turn["id"].clone();
    status
}

fn thread(result: &Value, include_turns: bool) -> Result<Value> {
    let t = &result["thread"];
    let state = match t["status"]["type"].as_str() {
        Some("notLoaded") => "UNLOADED",
        Some("idle") => "READY",
        Some("active") => "BUSY",
        Some("systemError") => "UNAVAILABLE",
        _ => return Err("unknown thread state"),
    };
    let id = required(t, "id").ok_or("missing thread id")?;
    let cwd = required(t, "cwd").ok_or("missing thread directory")?;
    let mut turns = Vec::new();
    if include_turns {
        for turn in t["turns"].as_array().ok_or("missing thread turns")? {
            turns.push(outcome(turn));
        }
    }
    Ok(json!({"kind":"thread","threadId":id,"directory":cwd,"state":state,"outcomes":turns}))
}

/// One atomic archive batch per committed item. Keep page order independent of
/// the live cursor. Never replay a turn's lifecycle from a history snapshot.
fn history(input: &Value, result: &Value) -> Result<Value> {
    let id = required(input, "threadId").ok_or("missing history thread")?;
    let mut batches = Vec::new();
    let mut turns = result["data"]
        .as_array()
        .ok_or("missing history data")?
        .iter()
        .collect::<Vec<_>>();
    if input.get("execution").is_some() || input["sortDirection"] == "desc" {
        turns.reverse();
    }
    for turn in turns {
        let turn_id = required(turn, "id").ok_or("missing history turn")?;
        let items = turn["items"].as_array().ok_or("missing history items")?;
        match TurnState::deserialize(&turn["status"]).map_err(|_| "unknown history state")? {
            TurnState::InProgress => continue,
            TurnState::Completed | TurnState::Failed | TurnState::Interrupted => {}
        }
        for entry in items {
            if entry["status"] == "inProgress" {
                continue;
            }
            let batch = item::project(turn_id, entry, true).ok_or("invalid history item")?;
            if !batch.is_empty() {
                batches.push(batch);
            }
        }
    }
    Ok(
        json!({"kind":"history","threadId":id,"cursor":input["cursor"],
        "nextCursor": result["nextCursor"],"batches":batches}),
    )
}

/// Used by the connector and for a recorded response that predates projections.
/// Explicit unsupported or invalid projections must never be reinterpreted.
pub fn project_reply(method: &str, input: &Value, result: &Value) -> Result<Value> {
    let mut projection = match method {
        "readThread" | "startThread" | "resumeThread" => thread(
            result,
            method == "readThread" && input["includeTurns"] == true,
        )?,
        "listThreadTurns" => history(input, result)?,
        "startTurn" => {
            let id = required(input, "threadId").ok_or("missing thread id")?;
            let turn = required(&result["turn"], "id").ok_or("missing turn id")?;
            json!({"kind":"accepted","threadId":id,"turnId":turn})
        }
        _ => return Err("unsupported request"),
    };
    projection["contractVersion"] = json!(VERSION);
    projection["method"] = json!(method);
    Ok(projection)
}

/// Additive response for existing methods. Invalid RPC data does not erase an
/// already executed command or instruct the caller to try a different method.
pub fn attach_reply(method: &str, input: &Value, reply: &mut Value) {
    if matches!(
        method,
        "readThread" | "startThread" | "resumeThread" | "listThreadTurns" | "startTurn"
    ) {
        reply["execution"] = project_reply(method, input, &reply["result"]).unwrap_or_else(
            |_| json!({"contractVersion":VERSION,"method":method,"kind":"invalid"}),
        );
    }
}
