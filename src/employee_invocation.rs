//! Local directory policy stays local; the platform supplies AgentConfig unchanged.
use crate::HttpError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Manifest {
    methods: Vec<Method>,
}
#[derive(Deserialize)]
struct Method {
    path: String,
    input_schema: InputSchema,
}
#[derive(Deserialize, Default)]
struct InputSchema {
    #[serde(default)]
    properties: BTreeMap<String, InputSchema>,
    #[serde(rename = "oneOf", default)]
    one_of: Vec<InputSchema>,
}

fn input_schema(path: &str) -> Result<InputSchema, HttpError> {
    let manifest: Manifest = serde_json::from_str(include_str!("../connector.json"))
        .map_err(|error| HttpError::internal(format!("方法合同无效: {error}")))?;
    let mut schema = manifest
        .methods
        .into_iter()
        .find(|method| method.path == path)
        .ok_or_else(|| HttpError::new(404, "不支持此远端调用方法"))?
        .input_schema;
    for branch in &mut schema.one_of {
        schema.properties.append(&mut branch.properties);
    }
    Ok(schema)
}

pub(crate) fn parameters(path: &str, body: Value, home: &str) -> Result<Value, HttpError> {
    let schema = input_schema(path)?;
    let source = body
        .as_object()
        .ok_or_else(|| HttpError::new(400, "调用参数必须为对象"))?;
    let mut body = source.clone();
    for key in source.keys() {
        if !schema.properties.contains_key(key) {
            return Err(HttpError::new(400, format!("远端不能设置参数 {key}")));
        }
    }
    let params = match source.get("params") {
        None => serde_json::Map::new(),
        Some(Value::Object(params)) => params.clone(),
        _ => return Err(HttpError::new(400, "params 必须为对象")),
    };
    if source.contains_key("params") {
        let allowed = schema
            .properties
            .get("params")
            .ok_or_else(|| HttpError::new(400, "此方法不支持 params"))?;
        for key in params.keys() {
            if !allowed.properties.contains_key(key) {
                return Err(HttpError::new(400, format!("远端不能设置参数 {key}")));
            }
        }
    }
    for value in [source.get("cwd"), params.get("cwd")].into_iter().flatten() {
        if !matches!(path, "/invoke/resumeThread" | "/invoke/startTurn")
            && !crate::device::same_directory(value.as_str(), home)
        {
            return Err(HttpError::new(409, "新会话和目录查询只接受设备用户主目录"));
        }
    }
    if let Some(mode) = params.get("collaborationMode") {
        let mode: CollaborationMode = serde_json::from_value(mode.clone())
            .map_err(|error| HttpError::new(400, format!("AgentConfig 协作参数无效: {error}")))?;
        if mode.mode != "default" {
            return Err(HttpError::new(400, "不支持此协作模式"));
        }
        if source
            .get("model")
            .is_some_and(|value| value.as_str() != Some(mode.settings.model.as_str()))
        {
            return Err(HttpError::new(400, "请求中的 AgentConfig 模型不一致"));
        }
    }
    {
        // Resolve the manifest's two ID locations once, before session
        // authorization. Top-level values take precedence, as in merge_params.
        if let Some(Value::Object(mut nested)) = body.remove("params") {
            for key in ["threadId", "turnId"] {
                if let Some(value) = nested.remove(key) {
                    body.entry(key).or_insert(value);
                }
            }
            body.insert("params".into(), Value::Object(nested));
        }
    }
    if path == "/invoke/listThreadTurns" && source.contains_key("execution") {
        if source["execution"]["contractVersion"] != crate::execution::VERSION
            || ["params", "limit", "sortDirection", "itemsView"]
                .iter()
                .any(|k| source.contains_key(*k))
        {
            return Err(HttpError::new(400, "历史命令版本或参数冲突"));
        }
        body.insert("limit".into(), json!(20));
        body.insert("sortDirection".into(), json!("desc"));
        body.insert("itemsView".into(), json!("full"));
    }
    if path == "/invoke/prepareProject"
        && (body.get("type").and_then(Value::as_str) != Some("LOCAL_DIRECTORY")
            || !crate::device::same_directory(body.get("directory").and_then(Value::as_str), home))
    {
        return Err(HttpError::new(403, "远端只能确认本机用户主目录"));
    }
    if path == "/invoke/startThread" {
        body.insert("cwd".into(), json!(home));
    }
    Ok(Value::Object(body))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CollaborationMode {
    mode: String,
    settings: CollaborationSettings,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CollaborationSettings {
    model: String,
    #[serde(rename = "developer_instructions")]
    _developer_instructions: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steering_uses_one_identity_for_authorization_and_dispatch() {
        for input in [
            json!({"params":{"threadId":"t","turnId":"u"},"input":"next"}),
            json!({"threadId":"t","params":{"turnId":"u"},"input":"next"}),
            json!({"turnId":"u","params":{"threadId":"t"},"input":"next"}),
            json!({"threadId":"t","turnId":"u","params":{"threadId":"other","turnId":"other"},"input":"next"}),
        ] {
            let body = parameters("/invoke/steerTurn", input, "/configured").unwrap();
            assert_eq!(
                body,
                json!({"threadId":"t","turnId":"u","params":{},"input":"next"})
            );
        }
        let invalid = json!({"threadId":"","params":{"threadId":"t"},"input":"next"});
        let body = parameters("/invoke/steerTurn", invalid, "/configured").unwrap();
        assert_eq!(body["threadId"], "");
        assert!(body.pointer("/params/threadId").is_none());
    }

    #[test]
    fn agent_config_is_preserved_and_never_supplied_from_local_state() {
        let body = json!({"threadId":"thread","input":"task","model":"platform-model","params":{"collaborationMode":{"mode":"default","settings":{"model":"platform-model","developer_instructions":"Platform Agent instructions"}}}});
        let result = parameters("/invoke/startTurn", body.clone(), "/configured").unwrap();
        assert_eq!(result["model"], body["model"]);
        assert_eq!(result["params"], body["params"]);
        assert!(result.get("cwd").is_none());
        let start = parameters(
            "/invoke/startThread",
            json!({"params":{"model":"platform-model","cwd":"/configured"}}),
            "/configured",
        )
        .unwrap();
        assert_eq!(start["params"]["model"], "platform-model");
        assert!(start["params"].get("developerInstructions").is_none());
    }
    #[test]
    fn remote_cannot_change_local_settings_or_use_raw_rpc() {
        for body in [
            json!({"cwd":"/other"}),
            json!({"params":{"config":{}}}),
            json!({"params":{"sandbox":"danger-full-access"}}),
            json!({"params":{"approvalPolicy":"never"}}),
        ] {
            assert!(parameters("/invoke/startThread", body, "/configured").is_err());
        }
        assert_eq!(
            parameters("/invoke/request", json!({}), "/configured")
                .unwrap_err()
                .status,
            404
        );
        assert!(parameters(
            "/invoke/prepareProject",
            json!({"type":"NEW_LOCAL_DIRECTORY","parent":"/tmp","name":"other"}),
            "/configured"
        )
        .is_err());
        assert!(parameters(
            "/invoke/prepareProject",
            json!({"type":"LOCAL_DIRECTORY","directory":"/other"}),
            "/configured"
        )
        .is_err());
        parameters(
            "/invoke/prepareProject",
            json!({"type":"LOCAL_DIRECTORY","directory":"/configured"}),
            "/configured",
        )
        .unwrap();
    }
}
