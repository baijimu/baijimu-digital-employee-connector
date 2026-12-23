//! Session ownership and directory pinning. Git worktrees are only resolved
//! for existing v5 sessions. New sessions use the device user's home.
use crate::{
    child_process::{git_environment, private_dir},
    employee::Access,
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
        "会话归属或原始执行目录无法确认，请检查当前设备及工作区。",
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
    pub employee: &'a Access,
    pub workspace: u64,
}
impl Scope<'_> {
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
    fn assign(&self, id: &str, home: &str) -> Result<(), HttpError> {
        use std::io::Write;
        let record = Assignment {
            binding: self.employee.session_namespace.clone(),
            workspace: self.workspace,
            source: home.into(),
            tree: None,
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
    fn directory(&self, root: &Path) -> Result<PathBuf, HttpError> {
        let path = Path::new(&self.source);
        if !path.is_absolute() || !path.is_dir() {
            return Err(conflict());
        }
        if let Some(name) = &self.tree {
            let parent = folder(root, &self.source, self.workspace)?;
            let task = parent.join(name);
            validate_tree(root, &self.source, &parent, &task)?;
            return Ok(task);
        }
        let canonical = path.canonicalize().map_err(|_| conflict())?;
        let matches = crate::device::same_directory(canonical.to_str(), &self.source);
        if !matches {
            return Err(conflict());
        }
        Ok(path.to_owned())
    }

    fn matches(&self, e: &Access) -> bool {
        self.binding == e.session_namespace && Path::new(&self.source).is_absolute()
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
pub(crate) fn event_workspace(root: &Path, id: &str) -> Option<u64> {
    let entry = read_assignment(root, id).ok()?;
    let employee = crate::employee::require(root).ok()?;
    entry.matches(&employee).then_some(entry.workspace)
}

pub(crate) fn invoke(
    path: &str,
    mut body: Value,
    employee: &Access,
    workspace: u64,
    client: &CodexClient,
    home: &str,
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
        let mut reply = crate::invoke::handle_invoke(path, &body, client, &scope)?;
        if path == "/invoke/readThread" {
            if let Some(original) = record.as_ref().filter(|r| r.tree.is_none()) {
                let cwd = &mut reply["result"]["thread"]["cwd"];
                if crate::device::same_directory(cwd.as_str(), &original.source) {
                    *cwd = json!(original.source);
                }
            }
        }
        return Ok(reply);
    }
    let task = if let Some(record) = record.as_ref() {
        record.directory(root)?
    } else {
        PathBuf::from(home)
    };
    if start || turn || resume {
        let expected = task.to_str().ok_or_else(conflict)?;
        for supplied in [body.get("cwd"), body.pointer("/params/cwd")]
            .into_iter()
            .flatten()
        {
            // Earlier worktree clients carried the repository root as their
            // session hint. Never use that hint to choose the actual path.
            if !crate::device::same_directory(supplied.as_str(), expected)
                && !record.as_ref().is_some_and(|r| {
                    r.tree.is_some() && crate::device::same_directory(supplied.as_str(), &r.source)
                })
            {
                return Err(conflict());
            }
        }
        if resume {
            if !body["params"].is_object() {
                body["params"] = json!({});
            }
            body["params"]["cwd"] = json!(task);
        } else {
            body["cwd"] = json!(task);
        }
    }
    let starting = start.then(|| client.begin_thread());
    let mut result = crate::invoke::handle_invoke(path, &body, client, &scope)?;
    if start || resume {
        let thread = &result["result"]["thread"];
        let returned = thread["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(conflict)?;
        if !crate::device::same_directory(
            thread["cwd"].as_str(),
            task.to_str().ok_or_else(conflict)?,
        ) || (resume && id.as_deref() != Some(returned))
        {
            client.shutdown();
            return Err(conflict());
        }
        if let Some(starting) = starting {
            starting.commit(returned, workspace, || scope.assign(returned, home))?;
        }
        result["result"]["thread"]["cwd"] = json!(task);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_directory_and_owner_survive_upgrade() {
        let dir = std::env::temp_dir().join(crate::random_event_id());
        fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let access = crate::employee::confirm(&dir).unwrap();
        crate::employee::save(&dir, &access).unwrap();
        let mut scope = Scope {
            root: &dir,
            employee: &access,
            workspace: 1,
        };
        let id = "../untrusted-thread";
        let old = dir.join("original");
        fs::create_dir(&old).unwrap();
        assert!(!scope.owns(id));
        scope.assign(id, old.to_str().unwrap()).unwrap();
        assert!(scope.assign(id, old.to_str().unwrap()).is_err());
        assert_eq!(scope.assignment(id).unwrap().directory(&dir).unwrap(), old);
        assert_eq!(event_workspace(&dir, id), Some(1));
        scope.workspace = 2;
        assert!(!scope.owns(id));
        scope.workspace = 1;
        fs::remove_dir(&old).unwrap();
        assert!(scope.assignment(id).unwrap().directory(&dir).is_err());
        let other = crate::employee::confirm(&dir).unwrap();
        scope.employee = &other;
        assert!(!scope.owns(id));
        assert!(record_path(&dir, id).starts_with(dir.join("owned-sessions")));
        fs::write(record_path(&dir, id), "invalid").unwrap();
        assert!(!scope.owns(id));
        fs::remove_dir_all(dir).unwrap();
    }
}
