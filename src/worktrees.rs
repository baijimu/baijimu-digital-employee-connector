//! Local task assignment binds a Codex thread to a registered Git worktree.
//! No remote request can select a path, ref, executable or checkout option.
use crate::{
    child_process::{private_dir, private_environment},
    employee::Employee,
    CodexClient, HttpError,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn io(e: std::io::Error) -> HttpError {
    HttpError::internal(format!("本机任务目录不可用: {e}"))
}
fn conflict() -> HttpError {
    HttpError::new(
        409,
        "会话不属于当前工作区和本机协作目录，或工作树已失效。请检查原工作树或新建会话。",
    )
}
fn git(root: &Path, source: &Path) -> Result<Command, HttpError> {
    let runtime = private_dir(root, "runtime").map_err(io)?;
    let hooks = private_dir(&runtime, "no-hooks").map_err(io)?;
    let mut cmd = Command::new("git");
    private_environment(&mut cmd, &runtime).map_err(io)?;
    cmd.current_dir(source)
        .stdin(Stdio::null())
        .arg("-c")
        .arg(format!("core.hooksPath={}", hooks.display()))
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
        ])
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "");
    Ok(cmd)
}
pub(crate) fn validate_source(root: &Path, source: &str) -> Result<(), HttpError> {
    let path = Path::new(source);
    if path.canonicalize().map_err(io)? != path
        || root.canonicalize().map_err(io)?.starts_with(path)
    {
        return Err(conflict());
    }
    let result = git(root, path)?
        .args(["rev-parse", "--show-prefix", "--verify", "HEAD^{commit}"])
        .output()
        .map_err(io)?;
    if !result.status.success() || !result.stdout.starts_with(b"\n") {
        return Err(HttpError::new(
            409,
            "独立工作树需要选择有提交记录的 Git 仓库根目录",
        ));
    }
    Ok(())
}

fn folder(root: &Path, source: &str, workspace: u64) -> Result<PathBuf, HttpError> {
    validate_source(root, source)?;
    let base = private_dir(root, "worktrees").map_err(io)?;
    let tenant = private_dir(&base, &workspace.to_string()).map_err(io)?;
    private_dir(&tenant, &format!("{:x}", Sha256::digest(source.as_bytes()))).map_err(io)
}

fn validate_tree(root: &Path, source: &str, parent: &Path, task: &Path) -> Result<(), HttpError> {
    if task.parent() != Some(parent)
        || task.canonicalize().map_err(|_| conflict())? != task
        || !fs::symlink_metadata(task.join(".git")).is_ok_and(|m| m.is_file())
    {
        return Err(conflict());
    }
    let listing = git(root, Path::new(source))?
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()
        .map_err(io)?;
    if listing.status.success()
        && listing
            .stdout
            .split(|b| *b == 0)
            .filter_map(|entry| entry.strip_prefix(b"worktree "))
            .filter_map(|s| std::str::from_utf8(s).ok())
            .any(|s| Path::new(s).canonicalize().is_ok_and(|p| p == task))
    {
        return Ok(());
    }
    Err(conflict())
}

fn binding(root: &Path, id: &str) -> Result<PathBuf, HttpError> {
    let dir = private_dir(root, "assignments").map_err(io)?;
    Ok(dir.join(format!("{:x}", Sha256::digest(id.as_bytes()))))
}

fn assign(root: &Path, id: &str, task: &Path) -> Result<(), HttpError> {
    use std::io::Write;
    let name = task
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(conflict)?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(binding(root, id)?)
        .map_err(io)?;
    file.write_all(name.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(io)
}

fn assigned(root: &Path, id: &str, parent: &Path) -> Result<PathBuf, HttpError> {
    let entry = binding(root, id)?;
    if !fs::symlink_metadata(&entry).is_ok_and(|m| m.is_file() && m.len() == 32) {
        return Err(conflict());
    }
    let name = fs::read_to_string(entry).map_err(io)?;
    if name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(conflict());
    }
    Ok(parent.join(name))
}

const PROFILE: &str = "baijimu-employee";

fn permissions() -> Result<Value, HttpError> {
    let program = crate::codex_binary::command();
    if !Path::new(&program).is_absolute() || !Path::new(&program).is_file() {
        return Err(HttpError::new(
            409,
            "独立工作树需要可定位的 codex 可执行文件",
        ));
    }
    Ok(json!({
        "allow_login_shell":false,
        "default_permissions":PROFILE,
        "permissions":{(PROFILE):{"filesystem":{
            ":minimal":"read",
            (program):"read",
            ":workspace_roots":{".":"write",".git":"read",".codex":"read",".agents":"read",
                "**/.env":"deny","**/.env.*":"deny","**/.npmrc":"deny","**/.netrc":"deny"}
        }}}
    }))
}

pub(crate) fn invoke(
    path: &str,
    mut body: Value,
    employee: &Employee,
    workspace: u64,
    client: &CodexClient,
) -> Result<Value, HttpError> {
    let start = path == "/invoke/startThread";
    let turn = path == "/invoke/startTurn";
    let resume = path == "/invoke/resumeThread";
    let root = client.state_dir();
    if !(start
        || turn
        || resume
        || matches!(path, "/invoke/steerTurn" | "/invoke/respondToRequest"))
    {
        return crate::invoke::handle_invoke(path, &body, client);
    }
    let source = employee.working_directory.as_deref().ok_or_else(conflict)?;
    let thread = if start {
        None
    } else {
        Some(
            body["threadId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| HttpError::new(400, "缺少会话编号"))?,
        )
    };
    if !employee.git_worktree {
        if let Some(id) = thread {
            if binding(root, id)?.try_exists().map_err(io)? {
                return Err(conflict());
            }
        }
        if Path::new(source).canonicalize().map_err(io)? != Path::new(source) {
            return Err(conflict());
        }
        return crate::invoke::handle_invoke(path, &body, client);
    }
    let policy = permissions()?;
    let parent = folder(root, source, workspace)?;
    let task = if start {
        let target = parent.join(format!("{:032x}", rand::random::<u128>()));
        let out = git(root, Path::new(source))?
            .args(["worktree", "add", "--detach"])
            .arg(&target)
            .arg("HEAD")
            .output()
            .map_err(io)?;
        if !out.status.success() {
            return Err(HttpError::new(
                409,
                "创建独立工作树失败，请检查 Git、文件权限和剩余空间",
            ));
        }
        target
    } else {
        assigned(root, thread.ok_or_else(conflict)?, &parent)?
    };
    validate_tree(root, source, &parent, &task)?;
    if start || turn || resume {
        if !body["params"].is_object() {
            body["params"] = json!({});
        }
        body["params"]["approvalPolicy"] = json!("never");
        if turn {
            // Inherit the verified thread profile. A legacy sandboxPolicy
            // override would discard the restricted read boundary.
            body.as_object_mut().unwrap().remove("cwd");
        } else {
            if start {
                body["cwd"] = json!(task);
            }
            body["params"]["cwd"] = json!(task);
            body["params"]["config"] = policy;
        }
    }
    let result = crate::invoke::handle_invoke(path, &body, client)?;
    if start || resume {
        let session = &result["result"];
        if session["thread"]["cwd"].as_str().map(Path::new) != Some(task.as_path())
            || session["activePermissionProfile"]["id"] != PROFILE
            || session["approvalPolicy"] != "never"
            || session["sandbox"]["networkAccess"] != false
            || session["runtimeWorkspaceRoots"] != json!([task])
        {
            client.shutdown();
            return Err(HttpError::new(
                409,
                "codex 未确认独立目录或受限权限配置，已关闭私有运行时。请检查本机版本及配置。",
            ));
        }
    }
    if start {
        let id = result
            .pointer("/result/thread/id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(conflict)?;
        assign(root, id, &task)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binding_is_immutable_and_cannot_supply_a_path() {
        let dir = std::env::temp_dir().join(format!("task-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let task = dir.join("ef".repeat(16));
        let id = "../untrusted-thread";
        assert!(assigned(&dir, id, &dir).is_err());
        assign(&dir, id, &task).unwrap();
        assert_eq!(assigned(&dir, id, &dir).unwrap(), task);
        assert!(assign(&dir, id, &task).is_err());
        let record = binding(&dir, id).unwrap();
        assert!(record.starts_with(dir.join("assignments")));
        fs::write(record, "../".repeat(10) + "ab").unwrap();
        assert!(assigned(&dir, id, &dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_runtime_refuses_external_links() {
        let dir = std::env::temp_dir().join(format!("link-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("personal")).unwrap();
        std::os::unix::fs::symlink(dir.join("personal"), dir.join("home")).unwrap();
        assert!(private_environment(&mut Command::new("git"), &dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
