//! Local consent follows this machine and the OS account running Bridge.
//! Routing still belongs to Bridge. No raw system identifier leaves this module.
use crate::HttpError;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

#[cfg(target_os = "macos")]
fn platform_id() -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout)
        .ok()?
        .lines()
        .find_map(|line| {
            let (_, id) = line.split_once("\"IOPlatformUUID\" = ")?;
            Some(id.trim_matches('"').to_owned())
        })
}
#[cfg(windows)]
fn platform_id() -> Option<String> {
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/reg.exe");
    let mut cmd = std::process::Command::new(exe);
    crate::child_process::device_command(&mut cmd);
    let out = cmd
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
            "/reg:64",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            if parts.next()? != "MachineGuid" || parts.next()? != "REG_SZ" {
                return None;
            }
            Some(parts.next()?.to_owned())
        })
}
#[cfg(not(any(windows, target_os = "macos")))]
fn platform_id() -> Option<String> {
    std::fs::read_to_string("/etc/machine-id").ok()
}

pub(crate) fn fingerprint() -> Result<&'static str, HttpError> {
    static ID: OnceLock<String> = OnceLock::new();
    if let Some(value) = ID.get() {
        return Ok(value);
    }
    let home = crate::home_dir();
    let codex = crate::device_codex_home();
    let id = platform_id().unwrap_or_default().trim().replace('-', "");
    if id.len() != 32
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
        || id.bytes().all(|b| b == b'0')
        || !home.is_absolute()
        || !codex.is_absolute()
    {
        return Err(HttpError::new(
            409,
            "无法确认设备、当前用户目录或 Codex 目录，请检查本机环境后重试",
        ));
    }
    let mut hash = Sha256::new();
    hash.update(b"baijimu-digital-employee-connector\0");
    hash.update(id.as_bytes());
    #[cfg(unix)]
    hash.update(unsafe { libc::geteuid() }.to_le_bytes());
    for path in [home, codex] {
        hash.update([0]);
        hash.update(path.as_os_str().as_encoded_bytes());
    }
    Ok(ID.get_or_init(|| format!("{:x}", hash.finalize())))
}

// Derive cwd independently from CODEX_HOME (which contains credentials).
pub(crate) fn user_home() -> Result<String, HttpError> {
    let home = crate::home_dir();
    let invalid = || HttpError::new(409, "当前系统用户主目录无效或不可访问");
    if !home.is_absolute() || !home.is_dir() {
        return Err(invalid());
    }
    let canonical = home.canonicalize().map_err(|_| invalid())?;
    if canonical.parent().is_none() {
        return Err(invalid());
    }
    let text = canonical.to_str().ok_or_else(invalid)?;
    #[cfg(windows)]
    let text = text
        .strip_prefix(r"\\?\")
        .filter(|s| s.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(text);
    if text.len() > 1024 || text.trim() != text || text.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok(text.into())
}
