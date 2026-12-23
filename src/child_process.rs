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
    matches!(
        name.as_str(),
        "CODEX_HOME" | "OPENAI_API_KEY" | "CODEX_API_KEY"
    ) || name.starts_with("BAIJIMU_")
        || name.starts_with("DIGITAL_EMPLOYEE_CONNECTOR_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_process_does_not_retain_parent_credentials() {
        let dir = std::env::temp_dir().join(format!("private-env-{:016x}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let mut cmd = Command::new("codex");
        let sensitive = [
            "AWS_SESSION_TOKEN",
            "GITHUB_TOKEN",
            "SSH_AUTH_SOCK",
            "BAIJIMU_LOCAL_APP_TOKEN_FILE",
            "OPENAI_API_KEY",
            "UNRELATED_SERVICE_KEY",
            "NODE_OPTIONS",
            "GIT_ASKPASS",
            "HTTPS_PROXY",
        ];
        for key in sensitive {
            cmd.env(key, "synthetic");
        }
        private_environment(&mut cmd, &dir).unwrap();
        let env: std::collections::HashMap<_, _> = cmd
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?, v?)))
            .collect();
        for key in sensitive {
            assert!(!env.contains_key(key));
        }
        assert_eq!(env["HOME"], dir.join("home").as_os_str());
        assert_eq!(env["USERPROFILE"], env["HOME"]);
        assert_eq!(env["GIT_TERMINAL_PROMPT"], "0");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn identifies_connector_private_environment_without_hiding_normal_user_environment() {
        assert!(is_connector_private_environment(OsStr::new("CODEX_HOME")));
        assert!(is_connector_private_environment(OsStr::new(
            "BAIJIMU_LOCAL_APP_EVENT_TOKEN_FILE"
        )));
        assert!(is_connector_private_environment(OsStr::new(
            "DIGITAL_EMPLOYEE_CONNECTOR_PORT"
        )));
        assert!(!is_connector_private_environment(OsStr::new("PATH")));
        assert!(!is_connector_private_environment(OsStr::new("HTTPS_PROXY")));
        assert!(is_connector_private_environment(OsStr::new(
            "OPENAI_API_KEY"
        )));
    }
}

// A process-local home changes normal credential discovery, not OS access rights.
// Start from zero: filtering known token names cannot cover user-defined secrets.
pub(crate) fn private_environment(
    command: &mut Command,
    root: &std::path::Path,
) -> std::io::Result<()> {
    let home = private_dir(root, "home")?;
    let temp = private_dir(root, "tmp")?;
    command.env_clear();
    for name in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TZ",
        "TERM",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .current_dir(&home)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("APPDATA", home.join("AppData/Roaming"))
        .env("LOCALAPPDATA", home.join("AppData/Local"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("TMPDIR", &temp)
        .env("TEMP", &temp)
        .env("TMP", &temp)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "credential.helper")
        .env("GIT_CONFIG_VALUE_0", "");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    Ok(())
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
