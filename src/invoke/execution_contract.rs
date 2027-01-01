use super::turn_request;
use crate::{employee_invocation::parameters, execution};
use serde_json::{json, Value};

fn exchange(method: &str, input: Value, result: Value) -> Value {
    let path = format!("/invoke/{method}");
    let checked = parameters(&path, input.clone(), "/work").unwrap();
    match method {
        "listThreadTurns" => {
            assert_eq!(checked["limit"], 20);
            assert_eq!(checked["itemsView"], "full");
            assert_eq!(checked["sortDirection"], "desc");
        }
        "startTurn" => {
            let (rpc, native) = turn_request(&path, &checked).unwrap();
            assert_eq!(rpc, "turn/start");
            assert_eq!(
                native["collaborationMode"]["settings"]["developer_instructions"],
                "instructions"
            );
            assert_eq!(native["model"], "fixture");
            assert!(native.get("execution").is_none());
        }
        _ => {}
    }
    let mut reply = json!({"result":result});
    execution::attach_reply(method, &checked, &mut reply);
    assert_ne!(reply["execution"]["kind"], "invalid");
    json!({"input":input,"reply":reply})
}

pub(crate) fn snapshot(entries: &[Value]) -> Value {
    let turns = json!([
        {"id":"ongoing","status":"inProgress","items":[entries[0]["params"]["item"]]},
        {"id":"turn-1","status":"completed","items":[entries[0]["params"]["item"],
            {"id":"pending","status":"inProgress"},entries[1]["params"]["item"]]},
        {"id":"failed","status":"failed","items":[]},
        {"id":"interrupted","status":"interrupted","items":[]}
    ]);
    let page = exchange(
        "listThreadTurns",
        execution::history_request("thread-1", Some("cursor"), true),
        json!({"data":turns,"nextCursor":"next"}),
    );
    let thread = exchange(
        "readThread",
        json!({"threadId":"thread-1","includeTurns":true}),
        json!({"thread":{"id":"thread-1","cwd":"/work","status":{"type":"active"},"turns":turns}}),
    );
    let accepted = exchange(
        "startTurn",
        execution::start_turn(
            "thread-1",
            "hello",
            "/work",
            "fixture",
            "instructions",
            None,
            true,
        )
        .unwrap(),
        json!({"turn":{"id":"turn-1","status":"inProgress"}}),
    );
    assert_eq!(
        page["reply"]["execution"]["batches"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    json!({"readThread":thread,"listThreadTurns":page,"startTurn":accepted})
}

#[test]
fn only_authorized_settings_reach_the_native_turn() {
    let path = "/invoke/startTurn";
    let to_native = |body| {
        let checked = parameters(path, body, "/work")?;
        turn_request(path, &checked).map(|(_, native)| native)
    };
    for level in ["off", "minimal", "low", "medium", "high", "xhigh", "max"] {
        let request = |versioned| {
            execution::start_turn(
                "t",
                "task",
                "/work",
                "model",
                "prompt",
                Some(level),
                versioned,
            )
        };
        assert!(request(false).is_err());
        let body = request(true).unwrap();
        let native = to_native(body.clone()).unwrap();
        assert_eq!(
            native["collaborationMode"]["settings"]["reasoning_effort"],
            if level == "off" { "none" } else { level }
        );
        for key in ["sandbox", "approvalPolicy"] {
            let mut invalid = body.clone();
            invalid[key] = json!("override");
            assert!(to_native(invalid).is_err());
            assert!(native.get(key).is_none());
        }
        for invalid in [
            Value::Null,
            json!({"contractVersion":"2.0.0","instructions":"ignored"}),
            json!({"contractVersion":"1.0.0","instructions":"prompt","reasoningLevel":"unknown"}),
        ] {
            let mut bad = body.clone();
            bad["execution"] = invalid;
            assert!(to_native(bad).is_err());
        }
        let mut conflict = body;
        conflict["params"] = json!({});
        assert!(to_native(conflict).is_err());
    }
    let legacy =
        execution::start_turn("t", "task", "/work", "model", "prompt", None, false).unwrap();
    let modern =
        execution::start_turn("t", "task", "/work", "model", "prompt", None, true).unwrap();
    assert_eq!(to_native(legacy).unwrap(), to_native(modern).unwrap());
}

#[test]
fn existing_methods_preserve_thread_and_turn_scope() {
    for (method, args) in [
        execution::open_thread(None, "model", "/work"),
        execution::open_thread(Some("t"), "model", "/work"),
    ] {
        let body = parameters(&format!("/invoke/{method}"), args, "/work").unwrap();
        assert_eq!(body["params"], json!({"model":"model","cwd":"/work"}));
    }
    for (method, args) in [
        execution::steer("t", "turn", "message"),
        execution::interrupt("t", "turn"),
    ] {
        let path = format!("/invoke/{method}");
        let checked = parameters(&path, args, "/work").unwrap();
        let (rpc, native) = turn_request(&path, &checked).unwrap();
        assert_eq!(native["threadId"], "t");
        assert_eq!(
            native[if rpc == "turn/steer" {
                "expectedTurnId"
            } else {
                "turnId"
            }],
            "turn"
        );
    }
}
