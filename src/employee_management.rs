use crate::{employee, AppState, HttpError};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Bind {
    name: String,
    description: String,
    enabled: bool,
    confirm_device: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    name: String,
    description: String,
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Configuration {
    working_directory: String,
    #[serde(default)]
    git_worktree: Option<bool>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Authorization {
    authorized_workspace_ids: std::collections::BTreeSet<u64>,
}

fn decode<T: serde::de::DeserializeOwned>(body: &Value) -> Result<T, HttpError> {
    serde_json::from_value(body.clone())
        .map_err(|error| HttpError::new(400, format!("管理请求无效: {error}")))
}

pub(crate) fn handle(
    method: &str,
    path: &str,
    body: &Value,
    state: &AppState,
) -> Option<Result<Value, HttpError>> {
    match (method, path) {
        ("GET", "/management/employee") => Some(read(state)),
        ("GET", "/management/workspaces") => Some(
            crate::employee_workspaces::list().map(|workspaces| json!({"workspaces":workspaces})),
        ),
        (
            "POST",
            "/management/employee/bind"
            | "/management/employee/stop"
            | "/management/employee/update"
            | "/management/employee/configure"
            | "/management/employee/authorize",
        ) => Some(change(path, body, state)),
        _ => None,
    }
}

fn read(state: &AppState) -> Result<Value, HttpError> {
    let client = state.client()?;
    let employee = employee::load(client.state_dir())?;
    view(employee, client.state_dir())
}

fn view(employee: Option<employee::Employee>, root: &std::path::Path) -> Result<Value, HttpError> {
    let bound = employee.as_ref().is_some_and(|e| e.binding().is_ok());
    let mut public = json!(employee);
    if let Some(obj) = public.as_object_mut() {
        obj.remove("binding");
        obj.remove("device");
        if !bound {
            obj.insert("enabled".into(), json!(false));
            obj.insert("authorizedWorkspaceIds".into(), json!([]));
        }
    }
    Ok(
        json!({"employee":public,"deviceBound":bound,"codexHome":crate::device_codex_home(),"taskRoot":root.join("worktrees")}),
    )
}

fn change(path: &str, body: &Value, state: &AppState) -> Result<Value, HttpError> {
    let mut client = state
        .runtime_operation
        .write()
        .map_err(|_| HttpError::internal("员工配置锁异常"))?;
    let directory = client.state_dir();
    let mut employee = if path == "/management/employee/bind" {
        let bind: Bind = decode(body)?;
        if !bind.confirm_device {
            return Err(HttpError::new(400, "需要设备主人确认专用设备绑定"));
        }
        let mut next = employee::Employee::registered(bind.name, bind.description, bind.enabled)?;
        if let Some(previous) = employee::load(directory)? {
            if previous.binding().is_ok() {
                return Err(HttpError::new(409, "本机已绑定员工，请修改现有员工"));
            }
            next.working_directory = previous.working_directory;
            next.git_worktree = previous.git_worktree;
        }
        next
    } else {
        employee::require(directory)?
    };
    let mut retire = path == "/management/employee/stop" || path == "/management/employee/bind";
    if !retire {
        employee.binding()?;
    }
    match path {
        "/management/employee/stop" => employee.enabled = false,
        "/management/employee/update" => {
            let identity: Identity = decode(body)?;
            employee.name = identity.name;
            employee.description = identity.description;
            employee.enabled = identity.enabled;
        }
        "/management/employee/configure" => {
            let configuration: Configuration = decode(body)?;
            let prepared =
                crate::project_preparation::local_directory(&configuration.working_directory)?;
            let isolated = configuration.git_worktree.unwrap_or(employee.git_worktree);
            if isolated {
                crate::worktrees::validate_source(directory, &prepared.directory)?;
            }
            let changed = employee.working_directory.as_ref() != Some(&prepared.directory)
                || employee.git_worktree != isolated;
            if changed
                && employee.working_directory.is_some()
                && client.status()["appServer"]["running"] == true
            {
                return Err(HttpError::new(
                    409,
                    "请先在本机停止执行，再切换目录或协作模式",
                ));
            }
            retire = changed && employee.working_directory.is_some();
            employee.git_worktree = isolated;
            employee.working_directory = Some(prepared.directory);
        }
        "/management/employee/authorize" => {
            let authorization: Authorization = decode(body)?;
            let added: Vec<_> = authorization
                .authorized_workspace_ids
                .difference(&employee.authorized_workspace_ids)
                .copied()
                .collect();
            if !added.is_empty() {
                let available = crate::employee_workspaces::list()?;
                if added.iter().any(|id| {
                    !available
                        .iter()
                        .any(|workspace| workspace.workspace_id == *id)
                }) {
                    return Err(HttpError::new(
                        403,
                        "只能授权本机平台账号当前可访问的工作区",
                    ));
                }
            }
            employee.authorized_workspace_ids = authorization.authorized_workspace_ids;
        }
        _ => (),
    }
    employee::save(directory, &employee)?;
    if retire {
        state.close_streams(|_| false);
        client.retire();
        *client = std::sync::Arc::new(crate::CodexClient::new(client.options.clone()));
    } else {
        state.close_streams(|workspace| employee.authorize(workspace).is_ok());
    }
    view(Some(employee), client.state_dir())
}
