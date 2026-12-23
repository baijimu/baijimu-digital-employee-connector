//! Device identity and method permissions come from Bridge. This local switch
//! records consent for the device environment, never workspace grants.
use crate::HttpError;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path};

const FILE: &str = "device-access.json";
const VERSION: &str = "1.0.0";

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Access {
    schema_version: String,
    environment: String,
    pub session_namespace: String,
    pub enabled: bool,
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Access {
    fn validate(&self) -> Result<(), HttpError> {
        if self.schema_version != VERSION
            || !hex(&self.environment, 64)
            || !hex(&self.session_namespace, 32)
        {
            return Err(HttpError::internal("本机启用记录无效"));
        }
        Ok(())
    }
    pub fn check_enabled(&self, client: &crate::CodexClient) -> Result<(), HttpError> {
        if !self.enabled || client.is_retired() {
            return Err(HttpError::coded(
                403,
                "本机已暂停接单",
                "EMPLOYEE_ACCESS_DENIED",
                serde_json::json!({}),
            ));
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, HttpError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(HttpError::internal(format!("读取本机启用状态失败: {e}"))),
    }
}

pub(crate) fn load(root: &Path) -> Result<Option<Access>, HttpError> {
    let Some(bytes) = read(&root.join(FILE))? else {
        return Ok(None);
    };
    let access: Access =
        serde_json::from_slice(&bytes).map_err(|_| HttpError::internal("本机启用记录损坏"))?;
    access.validate()?;
    Ok((access.environment == crate::device::fingerprint()?).then_some(access))
}

pub(crate) fn require(root: &Path) -> Result<Access, HttpError> {
    load(root)?.ok_or_else(|| {
        HttpError::coded(
            403,
            "请先在设备上确认启用",
            "DEVICE_CONSENT_REQUIRED",
            serde_json::json!({}),
        )
    })
}

// v5 session records refer to the former binding. Carry forward that opaque
// namespace only on the original device, never the directory or old grants.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Previous {
    schema_version: String,
    device: Option<String>,
    binding: Option<String>,
}
pub(crate) fn confirm(root: &Path) -> Result<Access, HttpError> {
    let environment = crate::device::fingerprint()?;
    let previous = if read(&root.join(FILE))?.is_none() {
        read(&root.join("employee.json"))?
            .map(|data| {
                serde_json::from_slice::<Previous>(&data)
                    .map_err(|_| HttpError::internal("旧员工记录损坏，请检查原始文件"))
            })
            .transpose()?
    } else {
        None
    };
    let session_namespace = match previous {
        Some(old)
            if old.schema_version == "2.0.0" && old.device.as_deref() == Some(environment) =>
        {
            old.binding
                .filter(|id| hex(id, 32))
                .ok_or_else(|| HttpError::internal("旧会话归属记录无效"))?
        }
        _ => format!("{:032x}", rand::random::<u128>()),
    };
    Ok(Access {
        schema_version: VERSION.into(),
        environment: environment.into(),
        session_namespace,
        enabled: true,
    })
}

pub(crate) fn save(directory: &Path, employee: &Access) -> Result<(), HttpError> {
    employee.validate()?;
    let bytes = serde_json::to_vec_pretty(employee)
        .map_err(|error| HttpError::internal(error.to_string()))?;
    let temporary = directory.join(format!("employee-{:016x}.tmp", rand::random::<u64>()));
    let result = (|| -> std::io::Result<()> {
        fs::create_dir_all(directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        #[cfg(not(unix))]
        {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(&temporary, directory.join(FILE))?;
        #[cfg(unix)]
        fs::File::open(directory)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|error| HttpError::internal(format!("保存启用记录失败: {error}")))
}

#[cfg(test)]
mod tests;
