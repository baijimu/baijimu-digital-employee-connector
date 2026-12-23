use crate::{employee, AppState, HttpError};
use serde_json::{json, Value};

pub(crate) fn handle(
    method: &str,
    path: &str,
    body: &Value,
    state: &AppState,
) -> Option<Result<Value, HttpError>> {
    match (method, path) {
        ("GET", "/management/employee") => Some(state.client().and_then(|client| view(&client))),
        (
            "POST",
            "/management/employee/enable"
            | "/management/employee/pause"
            | "/management/employee/resume"
            | "/management/employee/stop",
        ) => Some(change(path, body, state)),
        _ => None,
    }
}

fn view(client: &crate::CodexClient) -> Result<Value, HttpError> {
    let access = employee::load(client.state_dir())?;
    let home = crate::device::user_home();
    let (directory, error) = match home {
        Ok(path) => (Some(path), None),
        Err(error) => (None, Some(error.message)),
    };
    Ok(json!({
        "confirmed":access.is_some(),
        "enabled":!client.is_retired() && access.is_some_and(|access|access.enabled),
        "workingDirectory":directory,
        "homeError":error,
        "codexHome":client.active_codex_home(),
        "appServer":client.status()["appServer"]
    }))
}

fn change(path: &str, body: &Value, state: &AppState) -> Result<Value, HttpError> {
    let mut client = state
        .runtime_operation
        .write()
        .map_err(|_| HttpError::internal("本机运行状态锁异常"))?;
    let root = client.state_dir();
    let stop = path == "/management/employee/stop";
    let next = if path == "/management/employee/enable" {
        if body != &json!({"confirmDevice":true}) {
            return Err(HttpError::new(
                400,
                "请在本机确认允许使用设备账号和用户主目录",
            ));
        }
        if employee::load(root)?.is_some() {
            return Err(HttpError::new(409, "本机已确认，请使用恢复接单"));
        }
        crate::device::user_home()?;
        employee::confirm(root)
    } else {
        if body != &json!({}) {
            return Err(HttpError::new(400, "不接受额外设置"));
        }
        if path == "/management/employee/resume" {
            crate::device::user_home()?;
        }
        employee::require(root).map(|mut current| {
            current.enabled = path == "/management/employee/resume";
            current
        })
    };
    let saved = next.and_then(|access| employee::save(root, &access));
    // Emergency stop must also terminate the running process on disk failure.
    if stop || (saved.is_ok() && path == "/management/employee/pause") {
        state.close_streams();
    }
    if stop {
        client.retire();
    }
    saved?;
    // A failed write leaves the old generation retired. Only a successful
    // management operation can reopen it after persistence recovers.
    if client.is_retired() {
        *client = std::sync::Arc::new(crate::CodexClient::new(client.options.clone()));
    }
    view(&client)
}
