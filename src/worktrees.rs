//! Local task assignment binds a Codex thread to a registered Git worktree.
//! No remote request can select a path, ref, executable or checkout option.
use crate::{
    child_process::{git_environment, private_dir},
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
    git_environment(&mut cmd);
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

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    binding: String,
    workspace: u64,
    source: String,
    tree: Option<String>,
}

pub(crate) struct Scope<'a> {
    pub root: &'a Path,
    pub employee: &'a Employee,
    pub workspace: u64,
}
impl Scope<'_> {
    pub fn source(&self) -> Result<&str, HttpError> {
        self.employee
            .working_directory
            .as_deref()
            .ok_or_else(conflict)
    }
    pub fn owns(&self, id: &str) -> bool {
        self.assignment(id).is_ok()
    }
    fn assignment(&self, id: &str) -> Result<Assignment, HttpError> {
        let entry = read_assignment(self.root, id)?;
        if entry.workspace != self.workspace || !entry.matches(self.employee) {
            return Err(conflict());
        }
        Ok(entry)
    }
    fn assign(&self, id: &str, tree: Option<String>) -> Result<(), HttpError> {
        use std::io::Write;
        let record = Assignment {
            binding: self.employee.binding()?.into(),
            workspace: self.workspace,
            source: self.source()?.into(),
            tree,
        };
        let data = serde_json::to_vec(&record).map_err(|_| conflict())?;
        private_dir(self.root, "owned-sessions").map_err(io)?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(record_path(self.root, id))
            .map_err(io)?;
        file.write_all(&data)
            .and_then(|_| file.sync_all())
            .map_err(io)
    }
}
impl Assignment {
    fn matches(&self, e: &Employee) -> bool {
        e.binding().ok() == Some(self.binding.as_str())
            && e.working_directory.as_ref() == Some(&self.source)
            && e.git_worktree == self.tree.is_some()
    }
}
fn record_path(root: &Path, id: &str) -> PathBuf {
    root.join("owned-sessions")
        .join(format!("{:x}", Sha256::digest(id.as_bytes())))
}
fn read_assignment(root: &Path, id: &str) -> Result<Assignment, HttpError> {
    let path = record_path(root, id);
    if !fs::symlink_metadata(root.join("owned-sessions")).is_ok_and(|m| m.is_dir())
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 65536)
    {
        return Err(conflict());
    }
    let record: Assignment =
        serde_json::from_slice(&fs::read(path).map_err(io)?).map_err(|_| conflict())?;
    if record
        .tree
        .as_ref()
        .is_some_and(|name| name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(conflict());
    }
    Ok(record)
}
pub(crate) fn event_workspace(root: &Path, params: &Value) -> Option<u64> {
    let id = params
        .get("threadId")
        .or_else(|| params.pointer("/thread/id"))?
        .as_str()?;
    let entry = read_assignment(root, id).ok()?;
    let employee = crate::employee::require(root).ok()?;
    entry.matches(&employee).then_some(entry.workspace)
}

pub(crate) fn invoke(
    path: &str,
    mut body: Value,
    employee: &Employee,
    workspace: u64,
    client: &CodexClient,
) -> Result<Value, HttpError> {
    let root = client.state_dir();
    let scope = Scope {
        root,
        employee,
        workspace,
    };
    let start = path == "/invoke/startThread";
    let resume = path == "/invoke/resumeThread";
    let turn = path == "/invoke/startTurn";
    let id = body
        .get("threadId")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    if !start && id.is_none() {
        if body.get("threadId").is_some()
            || !matches!(
                path,
                "/invoke/status"
                    | "/invoke/listThreads"
                    | "/invoke/listSessions"
                    | "/invoke/listProjects"
                    | "/invoke/searchThreads"
                    | "/invoke/listApps"
                    | "/invoke/recentEvents"
            )
        {
            return Err(HttpError::new(400, "缺少会话编号"));
        }
        return crate::invoke::handle_invoke(path, &body, client, &scope);
    }
    let record = id.as_deref().map(|id| scope.assignment(id)).transpose()?;
    if !start
        && !resume
        && !turn
        && !matches!(path, "/invoke/steerTurn" | "/invoke/respondToRequest")
    {
        return crate::invoke::handle_invoke(path, &body, client, &scope);
    }
    let source = scope.source()?;
    if Path::new(source).canonicalize().map_err(io)? != Path::new(source) {
        return Err(conflict());
    }
    let mut tree = None;
    let task = if employee.git_worktree {
        let parent = folder(root, source, workspace)?;
        let name = if start {
            format!("{:032x}", rand::random::<u128>())
        } else {
            record.and_then(|r| r.tree).ok_or_else(conflict)?
        };
        let target = parent.join(&name);
        if start {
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
        }
        validate_tree(root, source, &parent, &target)?;
        tree = Some(name);
        target
    } else {
        PathBuf::from(source)
    };
    if start || turn {
        body["cwd"] = json!(task);
    }
    if resume {
        body["params"]["cwd"] = json!(task);
    }
    let result = crate::invoke::handle_invoke(path, &body, client, &scope)?;
    if start || resume {
        let thread = &result["result"]["thread"];
        let returned = thread["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(conflict)?;
        if thread["cwd"].as_str().map(Path::new) != Some(task.as_path())
            || (resume && id.as_deref() != Some(returned))
        {
            client.shutdown();
            return Err(conflict());
        }
        if start {
            scope.assign(returned, tree)?;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope_follows_binding_workspace_and_directory() {
        let dir = std::env::temp_dir().join(format!("task-{:016x}", rand::random::<u64>()));
        let mut employee = Employee::registered("test".into(), "".into(), true).unwrap();
        employee.working_directory = Some(dir.to_string_lossy().into_owned());
        fs::create_dir(&dir).unwrap();
        crate::employee::save(&dir, &employee).unwrap();
        let mut scope = Scope {
            root: &dir,
            employee: &employee,
            workspace: 1,
        };
        let id = "../untrusted-thread";
        assert!(!scope.owns(id));
        scope.assign(id, None).unwrap();
        assert!(scope.owns(id));
        assert!(scope.assign(id, None).is_err());
        assert_eq!(event_workspace(&dir, &json!({"threadId":id})), Some(1));
        scope.workspace = 2;
        assert!(!scope.owns(id));
        scope.workspace = 1;
        let mut other = employee.clone();
        other.working_directory = None;
        scope.employee = &other;
        assert!(!scope.owns(id));
        let mut other = Employee::registered("test".into(), "".into(), true).unwrap();
        other.working_directory = employee.working_directory.clone();
        scope.employee = &other;
        assert!(!scope.owns(id));
        assert!(record_path(&dir, id).starts_with(dir.join("owned-sessions")));
        fs::write(record_path(&dir, id), "invalid").unwrap();
        assert!(!scope.owns(id));
        fs::remove_dir_all(dir).unwrap();
    }
}
