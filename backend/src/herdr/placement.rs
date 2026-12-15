//! Position decisions, separate from creating or navigating a hosted Chat.
//!
//! Directory and Workspace resolution are separate steps: Resume must still
//! validate its native session and environment between them. No step creates a
//! Tab, starts an agent, persists history, or retries a failed host query.

use std::{borrow::Cow, path::Path, time::Duration};

use super::{HerdrClient, HerdrError, Workspace};

/// Inputs are already selected/approved local bindings, not Task or Run objects.
/// Node bindings may be the Run's saved bindings rather than today's zone paths.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Scenario<'a> {
    Launch { cwd: &'a str },
    Resume {
        historical_cwd: Option<&'a str>,
        git_timeout: Duration,
    },
}

/// A requirement for this process, not proof of its eventual actual cwd.
#[derive(Debug)]
pub(crate) enum ExecutionDirectory<'a> {
    Explicit(Cow<'a, str>),
    HerdrSelected,
}

impl ExecutionDirectory<'_> {
    pub(crate) fn as_deref(&self) -> Option<&str> {
        match self {
            Self::Explicit(cwd) => Some(cwd.as_ref()),
            Self::HerdrSelected => None,
        }
    }
}

/// A replacement strategy that has actually been selected, not a warning about
/// a hypothetical fallback. The caller merges these with non-position feedback.
#[derive(Debug)]
pub(crate) struct Degradation {
    pub element: &'static str,
    pub reason: String,
    pub strategy: String,
}

/// Retains the scenario and directory decision across Resume's intervening work.
pub(crate) struct DirectoryMapping<'a> {
    pub directory: ExecutionDirectory<'a>,
    pub degradation: Option<Degradation>,
}

#[derive(Debug)]
pub(crate) struct WorkspaceMapping {
    pub workspace: Option<Workspace>,
    pub degradation: Option<Degradation>,
}

#[derive(Debug)]
pub(crate) enum PlacementError {
    Herdr(HerdrError),
}

impl From<HerdrError> for PlacementError {
    fn from(error: HerdrError) -> Self { Self::Herdr(error) }
}

impl PlacementError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Herdr(error) => error.code(),
        }
    }

    pub(crate) fn message(&self) -> String {
        match self {
            Self::Herdr(error) => error.message(),
        }
    }
}

impl<'a> Scenario<'a> {
    pub(crate) async fn directory(self, herdr: &HerdrClient) -> Result<DirectoryMapping<'a>, HerdrError> {
        let (directory, degradation) = match self {
            Self::Launch { cwd } => (ExecutionDirectory::Explicit(Cow::Borrowed(cwd)), None),
            Self::Resume { historical_cwd, git_timeout, .. } => {
                recovery_directory(herdr, historical_cwd, git_timeout).await?
            }
        };
        Ok(DirectoryMapping { directory, degradation })
    }
}

impl DirectoryMapping<'_> {
    pub(crate) async fn workspace(&self, herdr: &HerdrClient) -> Result<WorkspaceMapping, PlacementError> {
        if herdr.placement_kind().is_none() {
            return Ok(WorkspaceMapping { workspace: None, degradation: None });
        }
        let name = self.directory.as_deref().and_then(|cwd| Path::new(cwd).file_name())
            .and_then(|name| name.to_str()).unwrap_or_else(|| herdr.workspace_name());
        automatic_workspace(herdr, name).await.map_err(Into::into)
    }
}

async fn automatic_workspace(herdr: &HerdrClient, name: &str) -> Result<WorkspaceMapping, HerdrError> {
    let inventory = herdr.workspace_inventory().await?;
    let default_name = herdr.workspace_name();
    let mut requested = None;
    let mut default = None;
    for row in &inventory.records {
        let id = super::client::nonempty(row.get(inventory.id_key))
            .ok_or_else(|| inventory.error("容器缺少 ID"))?;
        let label = super::client::nonempty(row.get(inventory.name_key))
            .ok_or_else(|| inventory.error("容器缺少名称"))?;
        let candidate = if label == name {
            &mut requested
        } else if label == default_name {
            &mut default
        } else {
            continue;
        };
        let (_, count) = candidate.get_or_insert((id, 0));
        *count += 1;
    }

    let (label, candidate) = if requested.is_none() && name != default_name {
        (default_name, default)
    } else {
        (name, requested)
    };
    let id = match candidate {
        None => return Err(HerdrError::WorkspaceNotFound { name: label.into() }),
        Some((id, 1)) => id,
        Some((_, matches)) => return Err(HerdrError::WorkspaceAmbiguous { name: label.into(), matches }),
    };
    if inventory.records.iter()
        .filter(|row| row.get(inventory.id_key).and_then(serde_json::Value::as_str) == Some(id))
        .nth(1).is_some()
    {
        return Err(inventory.error("所选容器 的 ID 重复"));
    }
    let degradation = (label != name).then(|| Degradation {
        element: "workspace",
        reason: format!("成功查询确认没有名为 “{name}” 的 {}。", herdr.workspace_kind()),
        strategy: format!("已改选配置的唯一默认 {}；工作目录不变。", herdr.workspace_kind()),
    });
    Ok(WorkspaceMapping { workspace: Some(Workspace { id: id.into(), label: label.into() }), degradation })
}

async fn recovery_directory<'a>(
    herdr: &HerdrClient,
    historical: Option<&'a str>,
    timeout: Duration,
) -> Result<(ExecutionDirectory<'a>, Option<Degradation>), HerdrError> {
    if let Some(cwd) = historical.filter(|cwd| Path::new(cwd).is_absolute()) {
        if Path::new(cwd).is_dir() {
            return Ok((ExecutionDirectory::Explicit(Cow::Borrowed(cwd)), None));
        }
        if let Some(root) = herdr.main_worktree_for(cwd, timeout).await? {
            let degradation = Degradation {
                element: "cwd",
                reason: format!("历史工作目录 {cwd} 不可用。"),
                strategy: format!("选用已确认归属的主工作树 {root}。"),
            };
            return Ok((ExecutionDirectory::Explicit(Cow::Owned(root)), Some(degradation)));
        }
    }
    let kind = herdr.workspace_kind();
    let app_limit = if herdr.is_app() { "App 不提供可核对历史 checkout 的准确工作树归属元数据。" } else { "" };
    Ok((ExecutionDirectory::HerdrSelected, Some(Degradation {
        element: "cwd",
        reason: format!("历史工作目录 {} 缺失或不可用，无法确认可用的主工作树。{app_limit}", historical.unwrap_or("（未记录）")),
        strategy: format!("由默认 {kind} 的 Herdr 宿主选择工作目录。"),
    })))
}
