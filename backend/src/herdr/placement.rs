//! Map a fixed execution directory to a display position, never the reverse.
use std::path::Path;

use super::{HerdrClient, HerdrError, Workspace};

/// A replacement strategy that has actually been selected, not a warning about
/// a hypothetical fallback. The caller merges these with non-position feedback.
#[derive(Debug)]
pub(crate) struct Degradation {
    pub element: &'static str,
    pub reason: String,
    pub strategy: String,
}

#[derive(Debug)]
pub(crate) struct WorkspaceMapping {
    pub workspace: Option<Workspace>,
    pub degradation: Option<Degradation>,
}

pub(crate) async fn workspace(herdr: &HerdrClient, cwd: &str) -> Result<WorkspaceMapping, HerdrError> {
    if herdr.placement_kind().is_none() {
        return Ok(WorkspaceMapping { workspace: None, degradation: None });
    }
    let name = Path::new(cwd).file_name().and_then(|name| name.to_str()).unwrap_or_else(|| herdr.workspace_name());
    automatic_workspace(herdr, name).await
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
