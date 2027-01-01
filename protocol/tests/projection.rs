use digital_employee_protocol::{history_request, legacy_notification, project_reply};
use serde_json::{json, Value};

#[test]
fn history_is_ordered_and_never_replays_lifecycle_or_unfinished_items() {
    let args = history_request("thread", Some("next"), true);
    let page = json!({"nextCursor":"cursor","data":[
        {"id":"running","status":"inProgress","items":[{"type":"bad"}]},
        {"id":"new","status":"failed","items":[{"type":"commandExecution","status":"inProgress"},{"type":"agentMessage","id":"out","text":"new"}]},
        {"id":"old","status":"interrupted","items":[{"type":"agentMessage","id":"out","text":"old"}]}
    ]});
    let result = project_reply("listThreadTurns", &args, &page).unwrap();
    assert_eq!(result["nextCursor"], "cursor");
    assert_eq!(result["cursor"], "next");
    let batches = result["batches"].as_array().unwrap();
    assert_eq!(batches.len(), 2);
    for (index, text) in ["old", "new"].iter().enumerate() {
        let frame = &batches[index][0];
        assert_eq!(frame["type"], "message");
        assert_eq!(frame["content"][0]["text"], *text);
        let notification = json!({"method":"item/completed","params":{"threadId":"thread","turnId":text,"item":{"type":"agentMessage","id":"out","text":text}}});
        assert_eq!(
            legacy_notification(&notification, "cursor").unwrap()["frames"][0],
            *frame
        );
    }
    assert_eq!(
        project_reply(
            "listThreadTurns",
            &history_request("thread", Some("next"), false),
            &page
        )
        .unwrap(),
        result
    );
    let mut bad = page;
    bad["data"][0]["status"] = json!("unrecognized");
    assert!(project_reply("listThreadTurns", &args, &bad).is_err());
}

#[test]
fn worker_projection_is_scoped_and_ignores_tool_text() {
    let request = json!({"threadId":"t","includeTurns":true});
    let result = json!({"thread":{"id":"t","cwd":"/dir","status":{"type":"active"},"turns":[
        {"id":"a","status":"completed","items":[{"type":"agentMessage","text":"answer"},{"type":"commandExecution","text":"private"}]},
        {"id":"b","status":"inProgress"},{"id":"c","status":"failed"},{"id":"d","status":"interrupted"},
        {"id":"e","status":"completed","items":[]}
    ]}});
    let view = project_reply("readThread", &request, &result).unwrap();
    assert_eq!(view["state"], "BUSY");
    assert_eq!(
        view["outcomes"],
        json!([
        {"turnId":"a","status":"SUCCEEDED","content":"answer"},
        {"turnId":"b","status":"PENDING"},{"turnId":"c","status":"FAILED"},
        {"turnId":"d","status":"CANCELLED"},{"turnId":"e","status":"INVALID"}])
    );
    assert_eq!(
        project_reply("readThread", &json!({"threadId":"t"}), &result).unwrap()["outcomes"],
        json!([])
    );
    for invalid in [Value::Null, json!({"contractVersion":"2.0.0"})] {
        assert!(legacy_notification(
            &json!({"execution":invalid,"method":"warning","params":{"message":"unsafe"}}),
            "cursor"
        )
        .is_err());
    }
}
