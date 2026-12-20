//! zone 登记列表：由后端以文件持久保存，电脑与手机共享同一份列表。
//!
//! 登记列表是**服务器**状态，不是浏览器的收藏夹：读取、登记与取消登记都经后端完成，取消登记只移除
//! 登记项，不删除目录或文件。登记项将稳定的用户 ID 绑定到服务器上的绝对目录路径；它可以是普通目录，也可以是一个
//! Git 工作树的根目录。新建操作按目录、Git 初始化、登记顺序保留部分效果；不扫描、聚合嵌套仓库。
//!
//! 持久化语义（P50）：
//! - 只有登记文件成功写入后才返回成功；写入先写同目录的临时文件并 `sync_all`，再原子替换登记文件。
//! - 登记文件不存在表示「还没有任何登记」，不是读取错误。
//! - 读取失败、权限不足或内容损坏都是**明确错误**，不会伪装成空列表；这时登记与取消登记都会失败，
//!   绝不覆盖原文件。
//! - 所有实例通过 FileStore 协调同一路径的读取与写入，两个调用者不会看到半写状态。

pub mod browse;
pub mod create;
pub mod git;
pub mod watch;

use std::fs;
use std::io;
use crate::files::{FileAccess, FileStore};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 登记文件在配置缺省时的相对路径（由配置加载按服务配置文件所在目录解析）。
pub const DEFAULT_REGISTRY_FILE: &str = ".data/zones.json";

/// 稳定 zone ID 与该 ID 在本服务器上的唯一目录绑定；不同 ID 可以绑定同一目录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredZone {
    pub id: String,
    pub path: String,
}

/// 登记文件的完整内容。
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryDocument {
    zones: Vec<RegisteredZone>,
}

/// 一次 zone 登记请求的明确失败类别。
#[derive(Debug)]
pub enum ZoneError {
    IdRequired,
    /// 没有填写路径。
    Required,
    /// 路径不是绝对路径：zone 指服务器上的目录，不能相对进程工作目录猜测。
    NotAbsolute,
    /// 路径在服务器上不存在。
    NotFound,
    /// 路径存在但不是目录。
    NotADirectory,
    /// 路径存在但无法访问（权限、坏的链接目标等）。
    Inaccessible(io::Error),
    /// 同一目录已经登记。
    AlreadyRegistered,
    /// 要取消的目录不在登记列表中。
    NotRegistered,
    /// 登记文件存在但无法读取。
    Unreadable(io::Error),
    /// 登记文件内容不是可理解的登记列表。
    Corrupt(String),
    /// 登记文件无法写入；原文件保持不变。
    WriteFailed(io::Error),
}

impl ZoneError {
    /// 机器可读的失败类别码。
    pub fn code(&self) -> &'static str {
        match self {
            Self::IdRequired => "zone-id-required",
            Self::Required => "path-required",
            Self::NotAbsolute => "path-not-absolute",
            Self::NotFound => "path-not-found",
            Self::NotADirectory => "not-a-directory",
            Self::Inaccessible(_) => "path-inaccessible",
            Self::AlreadyRegistered => "already-registered",
            Self::NotRegistered => "not-registered",
            Self::Unreadable(_) => "registry-unreadable",
            Self::Corrupt(_) => "registry-corrupt",
            Self::WriteFailed(_) => "registry-write-failed",
        }
    }

    /// 面向使用者的说明；存储类错误明确说明原登记文件未被修改。
    pub fn message(&self) -> String {
        match self {
            Self::IdRequired => "请填写稳定的 zone ID（建议 namespace/name）；ID 不能重复。".to_string(),
            Self::Required => "请填写服务器上的目录路径。".to_string(),
            Self::NotAbsolute => "zone 路径必须是服务器上的绝对路径。".to_string(),
            Self::NotFound => "该路径在服务器上不存在。".to_string(),
            Self::NotADirectory => "该路径不是目录。".to_string(),
            Self::Inaccessible(error) => format!("无法访问该路径：{error}"),
            Self::AlreadyRegistered => "该 zone ID 已登记；如需更换本机目录请使用重新绑定。".to_string(),
            Self::NotRegistered => "该 zone ID 未在本机登记绑定。".to_string(),
            Self::Unreadable(error) => {
                format!("读取 zone 登记列表失败：{error}。原登记文件未被修改。")
            }
            Self::Corrupt(reason) => {
                format!("zone 登记文件内容已损坏：{reason}。未覆盖原文件。")
            }
            Self::WriteFailed(error) => {
                format!("保存 zone 登记列表失败：{error}。原登记文件未被修改。")
            }
        }
    }
}

/// 持久保存在一个 JSON 文件里的 zone 登记列表。
pub struct Zones {
    registry_file: PathBuf,
    files: FileStore,
}

impl Zones {
    pub fn new(registry_file: PathBuf) -> Self {
        Self {
            registry_file,
            files: FileStore::default(),
        }
    }

    /// 登记文件位置（启动日志与测试观察用）。
    pub fn registry_file(&self) -> &Path {
        &self.registry_file
    }

    /// 读取当前登记列表；文件尚不存在时是空列表（首次启动）。
    pub async fn list(&self) -> Result<Vec<RegisteredZone>, ZoneError> {
        self.files.with(std::slice::from_ref(&self.registry_file), |access| self.read(access))
            .map_err(ZoneError::Unreadable)?
    }

    /// 登记一个真实存在的服务器目录；成功返回登记后的完整列表。
    pub async fn register(&self, id: &str, input: &str) -> Result<Vec<RegisteredZone>, ZoneError> {
        let id = checked_id(id)?;
        let candidate = canonical_candidate(input)?;
        self.change(|zones| {
            if zones.iter().any(|entry| entry.id == id) {
                return Err(ZoneError::AlreadyRegistered);
            }
            zones.push(RegisteredZone { id, path: candidate });
            Ok(())
        })
    }

    /// Rebind an existing immutable ID without creating a directory.
    pub async fn rebind(&self, id: &str, input: &str) -> Result<Vec<RegisteredZone>, ZoneError> {
        let id = checked_id(id)?;
        let candidate = canonical_candidate(input)?;
        self.change(|zones| {
            let entry = zones.iter_mut().find(|entry| entry.id == id).ok_or(ZoneError::NotRegistered)?;
            entry.path = candidate;
            Ok(())
        })
    }

    pub async fn resolve(&self, id: &str) -> Result<String, ZoneError> {
        let zones = self.list().await?;
        zones.into_iter().find(|entry| entry.id == id).map(|entry| entry.path).ok_or(ZoneError::NotRegistered)
    }

    /// 取消一个登记；不检查目录是否仍然存在，也不删除任何目录或文件。
    pub async fn unregister(&self, input: &str) -> Result<Vec<RegisteredZone>, ZoneError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ZoneError::Required);
        }

        self.change(|zones| {
            let before = zones.len();
            zones.retain(|entry| entry.id != trimmed);
            if zones.len() == before {
                return Err(ZoneError::NotRegistered);
            }
            Ok(())
        })
    }

    /// 读取并校验登记文件；文件不存在是空列表，其余失败都是明确错误。
    fn read(&self, access: &FileAccess) -> Result<Vec<RegisteredZone>, ZoneError> {
        match access.read_to_string(&self.registry_file) {
            Ok(raw) => {
                let document: RegistryDocument = serde_json::from_str(&raw)
                    .map_err(|error| ZoneError::Corrupt(format!("{error}；旧登记格式不受支持，请显式提供路径和 zone ID，禁止推测 ID")))?;
                validate(&document.zones)?;
                Ok(document.zones)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(ZoneError::Unreadable(error)),
        }
    }

    /// Read, validate, mutate and publish under one shared resource scope.
    fn change(&self, change: impl FnOnce(&mut Vec<RegisteredZone>) -> Result<(), ZoneError>) -> Result<Vec<RegisteredZone>, ZoneError> {
        self.files.with(std::slice::from_ref(&self.registry_file), |access| {
            access.update_json(
                &self.registry_file,
                |access| self.read(access).map(|zones| RegistryDocument { zones }),
                |document| {
                    change(&mut document.zones)
                },
                |document| serde_json::to_vec_pretty(document).map_err(|error| {
                    ZoneError::WriteFailed(io::Error::new(io::ErrorKind::InvalidData, error))
                }),
                ZoneError::WriteFailed,
            ).map(|(document, ())| document.zones)
        }).map_err(ZoneError::Unreadable)?
    }
}

/// 登记项必须有非空 ID 和路径；唯一性只约束 ID，不约束目录。
fn validate(zones: &[RegisteredZone]) -> Result<(), ZoneError> {
    let mut seen = Vec::with_capacity(zones.len());
    for entry in zones {
        if entry.path.trim().is_empty() {
            return Err(ZoneError::Corrupt("登记项缺少路径".to_string()));
        }
        if entry.id.trim().is_empty() || entry.id != entry.id.trim() {
            return Err(ZoneError::Corrupt("登记项需要非空 zone ID；旧登记格式不受支持，请显式提供路径和 zone ID".to_string()));
        }
        if seen.contains(&entry.id) {
            return Err(ZoneError::Corrupt("登记项包含重复 zone ID".to_string()));
        }
        seen.push(entry.id.clone());
    }
    Ok(())
}

fn checked_id(input: &str) -> Result<String, ZoneError> {
    let id = input.trim();
    if id.is_empty() { return Err(ZoneError::IdRequired); }
    Ok(id.to_owned())
}

/// 校验并规范化一个待登记路径：必须是服务器上的绝对、真实存在的目录。
fn canonical_candidate(input: &str) -> Result<String, ZoneError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ZoneError::Required);
    }

    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err(ZoneError::NotAbsolute);
    }

    let metadata = fs::metadata(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => ZoneError::NotFound,
        _ => ZoneError::Inaccessible(error),
    })?;
    if !metadata.is_dir() {
        return Err(ZoneError::NotADirectory);
    }

    let canonical = fs::canonicalize(path).map_err(ZoneError::Inaccessible)?;
    Ok(display_path(&canonical))
}

/// Windows 的 `canonicalize` 返回 `\\?\C:\…` 形式；存回用户可读的普通绝对路径。
pub(crate) fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text
    }
}

/// 路径身份：Windows 上大小写不敏感，结尾分隔符不影响同一性。
pub(crate) fn path_key(path: &str) -> String {
    let trimmed = path.trim();
    let trimmed = if trimmed.len() > 3 {
        trimmed.trim_end_matches(['\\', '/'])
    } else {
        trimmed
    };
    if cfg!(windows) {
        // 同一目录可能以 `/` 或 `\` 书写；登记身份按 Windows 的大小写与分隔符规则比较。
        trimmed.replace('/', "\\").to_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn same_path(left: &str, right: &str) -> bool {
    path_key(left) == path_key(right)
}

#[derive(Debug)]
pub(crate) enum LookupError { Registry(ZoneError), Browse(browse::BrowseError) }

pub(crate) async fn registered_zone(state: &crate::AppState, requested: &str) -> Result<String, LookupError> {
    let zones = state.zones.list().await.map_err(LookupError::Registry)?;
    state.zone_watch.reconcile(&zones).await;
    browse::registered_root(&zones, requested).map(str::to_owned).map_err(LookupError::Browse)
}

pub(crate) enum CreationError {
    Registry(ZoneError), NotConfigured(std::sync::Arc<str>), Create(create::CreateZoneError), TaskFailed,
    Registration { path: String, error: ZoneError },
}

pub(crate) async fn create_zone(state: &crate::AppState, id: String, name: String) -> Result<Vec<RegisteredZone>, CreationError> {
    if id.trim().is_empty() { return Err(CreationError::Registry(ZoneError::IdRequired)); }
    let zones = state.zones.list().await.map_err(CreationError::Registry)?;
    if zones.iter().any(|zone| zone.id == id.trim()) { return Err(CreationError::Registry(ZoneError::AlreadyRegistered)); }
    let parent = state.create_parent_directory.clone().map_err(CreationError::NotConfigured)?;
    let timeout = state.git_timeout;
    let sync_state = state.sync_state.clone();
    let created = tokio::task::spawn_blocking(move || create::create_and_init(&parent, &name, sync_state.command(timeout))).await
        .map_err(|_| CreationError::TaskFailed)?.map_err(CreationError::Create)?;
    let path = display_path(&created);
    let zones = state.zones.register(&id, &path).await.map_err(|error| CreationError::Registration { path, error })?;
    state.zone_watch.reconcile(&zones).await;
    Ok(zones)
}

pub(crate) async fn register_zone(state: &crate::AppState, id: &str, path: &str) -> Result<Vec<RegisteredZone>, ZoneError> {
    let zones = state.zones.register(id, path).await?;
    state.zone_watch.reconcile(&zones).await;
    Ok(zones)
}

pub(crate) async fn rebind_zone(state: &crate::AppState, id: &str, path: &str) -> Result<Vec<RegisteredZone>, ZoneError> {
    let zones = state.zones.rebind(id, path).await?;
    state.zone_watch.reconcile(&zones).await;
    Ok(zones)
}

pub(crate) async fn unregister_zone(state: &crate::AppState, id: &str) -> Result<Vec<RegisteredZone>, ZoneError> {
    let zones = state.zones.unregister(id).await?;
    state.zone_watch.reconcile(&zones).await;
    Ok(zones)
}
