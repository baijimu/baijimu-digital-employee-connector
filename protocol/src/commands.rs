//! The operation is fixed by the authorized method. No request may select an
//! arbitrary RPC or override the employee's local execution policy.
use super::VERSION;
use serde_json::{json, Value};

pub fn history_request(thread: &str, cursor: Option<&str>, versioned: bool) -> Value {
    if versioned {
        json!({"threadId":thread,"cursor":cursor,"execution":{"contractVersion":VERSION}})
    } else {
        json!({"threadId":thread,"cursor":cursor,"limit":20,"sortDirection":"desc","itemsView":"full"})
    }
}

pub fn history_records(input: &Value, result: &Value) -> Result<Vec<Value>, &'static str> {
    let mut records = result["data"]
        .as_array()
        .ok_or("missing history data")?
        .clone();
    if input.get("execution").is_some() || input["sortDirection"] == "desc" {
        records.reverse();
    }
    Ok(records)
}

/// Thread creation and resume existed before any execution protocol was
/// negotiated. Instructions and model reasoning belong to a turn only.
fn thread_parameters(model: &str, cwd: &str) -> Value {
    json!({"model":model,"cwd":cwd})
}

pub fn selection_present(runtime: &str, configuration: &Value) -> bool {
    runtime == "codex"
        && (!configuration["deviceId"].is_null() || !configuration["connector"].is_null())
}

pub fn start_turn(
    thread: &str,
    text: &str,
    cwd: &str,
    model: &str,
    instructions: &str,
    level: Option<&str>,
    versioned: bool,
) -> Result<Value, &'static str> {
    let mut body = json!({"threadId":thread,"input":text,"cwd":cwd,"model":model});
    if level.is_some_and(|value| !supported(value)) {
        return Err("unsupported reasoning level");
    }
    if versioned {
        body["execution"] =
            json!({"contractVersion":VERSION,"instructions":instructions,"reasoningLevel":level});
    } else {
        if level.is_some() {
            return Err("device does not support reasoning selection");
        }
        body["params"] = json!({"collaborationMode":collaboration(model,instructions)});
    }
    Ok(body)
}

fn collaboration(model: &str, instructions: &str) -> Value {
    json!({"mode":"default","settings":{"model":model,"developer_instructions":instructions}})
}

/// Resolve a versioned command once. Never merge a caller's native settings.
pub fn turn_settings(body: &Value) -> Result<Value, &'static str> {
    let command = &body["execution"];
    if command["contractVersion"] != VERSION || body.get("params").is_some() {
        return Err("invalid or conflicting execution command");
    }
    let model = super::required(body, "model").ok_or("missing model")?;
    let instructions = command["instructions"]
        .as_str()
        .ok_or("missing instructions")?;
    let mut settings = collaboration(model, instructions);
    match &command["reasoningLevel"] {
        Value::Null => {}
        Value::String(level) if supported(level) => {
            let effort = if level == "off" {
                "none"
            } else {
                level.as_str()
            };
            settings["settings"]["reasoning_effort"] = json!(effort);
        }
        _ => return Err("unsupported reasoning level"),
    }
    Ok(settings)
}

fn supported(level: &str) -> bool {
    matches!(
        level,
        "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
    )
}

pub fn supports_reasoning(mode: &Value, level: &Value) -> bool {
    mode == "openai_effort" && level.as_str().is_some_and(supported)
}

pub fn open_thread(thread: Option<&str>, model: &str, cwd: &str) -> (&'static str, Value) {
    let params = thread_parameters(model, cwd);
    match thread {
        Some(id) => ("resumeThread", json!({"threadId":id,"params":params})),
        None => ("startThread", json!({"params":params})),
    }
}

pub fn read_thread(id: &str, include_turns: bool) -> Value {
    json!({"threadId":id,"includeTurns":include_turns})
}

pub fn pending(id: &str) -> (&'static str, Value) {
    ("pendingRequests", json!({"threadId":id}))
}

pub fn respond(thread: &str, turn: &str, request: Value, result: Value) -> (&'static str, Value) {
    (
        "respondToRequest",
        json!({"threadId":thread,"turnId":turn,"requestId":request,"result":result}),
    )
}

pub fn steer(thread: &str, turn: &str, text: &str) -> (&'static str, Value) {
    (
        "steerTurn",
        json!({"threadId":thread,"turnId":turn,"input":text}),
    )
}

pub fn interrupt(thread: &str, turn: &str) -> (&'static str, Value) {
    ("interruptTurn", json!({"threadId":thread,"turnId":turn}))
}
