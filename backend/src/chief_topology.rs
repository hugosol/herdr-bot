//! Chief-rooted Agent topology: which Agent a chief dispatched, with the
//! delegation/run identity needed for query and display.
//!
//! This is a projection, not a resume prerequisite. The durable data lives in
//! pi-durable's data directory when configured; without it the file sits next
//! to the session history so the same code path stays testable.

use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{clock::Clock, config::Config, files::FileStore};

const VERSION: u8 = 1;
pub(crate) const TOPOLOGY_VERSION: u8 = VERSION;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AgentTopology {
    version: u8,
    /// One-time projection backfill from the independent records. A missing or
    /// older file is false and triggers a full scan; later reads only merge the
    /// journal for new dispatches.
    #[serde(default)]
    backfilled: bool,
    agents: BTreeMap<String, AgentNode>,
}

/// One dispatched Agent. `root` and `parent` are materialized so a tree can be
/// rendered without walking delegation records.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AgentNode {
    pub(crate) agent_id: String,
    pub(crate) root: String,
    pub(crate) parent: AgentParent,
    pub(crate) delegation_id: String,
    pub(crate) source_task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) run_id: Option<String>,
    pub(crate) claim_id: String,
    pub(crate) created_at: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum AgentParent {
    Chief { agent_id: String },
    Task { run_id: String, node_id: String, execution_id: String },
}

pub(crate) struct Topology {
    file: PathBuf,
    clock: Arc<dyn Clock>,
}

impl Topology {
    pub(crate) fn new(config: &Config, clock: Arc<dyn Clock>) -> Self {
        let file = match &config.pi_durable {
            Some(durable) => durable.data_directory.join("agent-topology.json"),
            None => config.data_directory.join("session-history.topology.json"),
        };
        Self { file, clock }
    }

    fn access<T>(
        &self,
        write: bool,
        action: impl FnOnce(&mut AgentTopology) -> io::Result<(T, bool)>,
    ) -> io::Result<T> {
        FileStore.with(std::slice::from_ref(&self.file), |access| {
            let mut topology = match access.read(&self.file) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => AgentTopology {
                    version: VERSION,
                    backfilled: false,
                    agents: BTreeMap::new(),
                },
                Err(error) => return Err(error),
            };
            if topology.version != VERSION {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported agent topology version",
                ));
            }
            let (result, changed) = action(&mut topology)?;
            if write && changed {
                if let Some(parent) = self.file.parent() {
                    access.create_dir_all(parent)?;
                }
                access.replace(
                    &self.file,
                    &serde_json::to_vec_pretty(&topology).map_err(io::Error::other)?,
                )?;
            }
            Ok(result)
        })?
    }

    /// Idempotent: an existing Agent keeps its original edge and timestamp.
    pub(crate) fn upsert(&self, mut node: AgentNode) -> io::Result<()> {
        self.access(true, |topology| {
            let inserted = !topology.agents.contains_key(&node.agent_id);
            if inserted {
                node.created_at = self.clock.unix_millis();
                topology.agents.insert(node.agent_id.clone(), node);
            }
            Ok(((), inserted))
        })
    }

    /// Backfill missing nodes from the independent records; never overwrites an
    /// edge that a live dispatch already wrote.
    pub(crate) fn merge(&self, nodes: Vec<AgentNode>) -> io::Result<()> {
        self.access(true, |topology| {
            let mut changed = false;
            for mut node in nodes {
                if !topology.agents.contains_key(&node.agent_id) {
                    node.created_at = self.clock.unix_millis();
                    topology.agents.insert(node.agent_id.clone(), node);
                    changed = true;
                }
            }
            Ok(((), changed))
        })
    }

    pub(crate) fn needs_backfill(&self) -> io::Result<bool> {
        self.access(false, |topology| Ok((!topology.backfilled, false)))
    }

    /// One-time (per file) historical scan. The marker is written even when the
    /// records are empty, so later requests never re-read every Run.
    pub(crate) fn backfill(&self, nodes: Vec<AgentNode>) -> io::Result<()> {
        self.access(true, |topology| {
            let mut changed = !topology.backfilled;
            for mut node in nodes {
                if !topology.agents.contains_key(&node.agent_id) {
                    node.created_at = self.clock.unix_millis();
                    topology.agents.insert(node.agent_id.clone(), node);
                    changed = true;
                }
            }
            topology.backfilled = true;
            Ok(((), changed))
        })
    }

    pub(crate) fn view(&self, root: Option<&str>) -> io::Result<Vec<AgentNode>> {
        self.access(false, |topology| {
            Ok((
                topology
                    .agents
                    .values()
                    .filter(|node| root.map_or(true, |root| node.root == root))
                    .cloned()
                    .collect(),
                false,
            ))
        })
    }
}
