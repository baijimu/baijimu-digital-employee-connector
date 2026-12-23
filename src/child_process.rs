use std::ffi::OsStr;
use std::process::Command;

pub fn isolate_from_connector_environment(command: &mut Command) {
    for (name, _) in std::env::vars_os() {
        if is_connector_private_environment(&name) {
            command.env_remove(name);
        }
    }
}

fn is_connector_private_environment(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    ["BAIJIMU_", "BRIDGE_AGENT_", "DIGITAL_EMPLOYEE_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

pub(crate) fn device_command(command: &mut Command) {
    isolate_from_connector_environment(command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
}

pub(crate) fn git_environment(command: &mut Command) {
    device_command(command);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        command.env_remove(key);
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
}

#[test]
fn inherits_device_settings_but_not_host_secrets() {
    for key in [
        "CODEX_HOME",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "HOME",
        "SSH_AUTH_SOCK",
        "HTTPS_PROXY",
    ] {
        assert!(!is_connector_private_environment(OsStr::new(key)));
    }
    for key in [
        "BAIJIMU_LOCAL_APP_TOKEN_FILE",
        "Baijimu_local_app_event_token_file",
        "BRIDGE_AGENT_TOKEN",
        "DIGITAL_EMPLOYEE_CONNECTOR_HOME",
    ] {
        assert!(is_connector_private_environment(OsStr::new(key)));
    }
}

pub(crate) fn private_dir(
    root: &std::path::Path,
    name: &str,
) -> std::io::Result<std::path::PathBuf> {
    use std::{fs, io};
    let dir = root.join(name);
    match fs::create_dir(&dir) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let actual = dir.canonicalize()?;
    if actual != root.canonicalize()?.join(name) || !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "私有目录不能指向其他位置",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(actual)
}
