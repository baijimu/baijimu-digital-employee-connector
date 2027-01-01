use crate::{employee, employee_invocation, AppState, HttpError};
use serde_json::{json, Value};

pub(crate) fn invoke_http(
    path: &str,
    bytes: &[u8],
    workspace: u64,
    state: &AppState,
) -> Result<Value, HttpError> {
    let _guard = state
        .runtime_operation
        .read()
        .map_err(|_| HttpError::internal("员工配置锁异常"))?;
    let client = _guard.clone();
    let employee = employee::require(client.state_dir())?;
    employee.check_enabled(&client)?;
    // This request is now accepted. Pausing must not wait for its Codex RPC.
    drop(_guard);
    let body = if bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(bytes).map_err(|error| HttpError::new(400, error.to_string()))?
    };
    let home = crate::device::user_home()?;
    let body = employee_invocation::parameters(path, body, &home)?;
    match path {
        "/invoke/employeeProfile" => {
            let manifest: Value =
                serde_json::from_str(include_str!("../connector.json")).expect("valid manifest");
            Ok(
                json!({"name":manifest["name"],"description":manifest["description"],"runtime":"codex","workingDirectory":home}),
            )
        }
        "/invoke/prepareProject" => Ok(json!({"directory":home,"projectId":null})),
        _ => {
            let mut result =
                crate::sessions::invoke(path, body.clone(), &employee, workspace, &client, &home)?;
            if let Some(method) = path.strip_prefix("/invoke/") {
                crate::execution::attach_reply(method, &body, &mut result);
            }
            Ok(result)
        }
    }
}
