use anyhow::Result;
use rusqlite::{Connection, Row, params};
use serde::Serialize;

use super::{AppState, HistoryQuery, LaunchOptions, display_name, valid_text};
use crate::agents::Error;

const PAGE_SIZE: usize = 50;

// A match selects the whole group. Never search display-name fallbacks: those can be IDs.
const DIRECTORY: &str = "
    SELECT agent_id, first_recorded_at, NULL AS harness, NULL AS session_id FROM agents AS c
    WHERE (?1 IS NULL OR agent_id=?1) AND (
        ?2='' OR instr(lower(title),?2) OR instr(lower(memo),?2) OR EXISTS (
            SELECT 1 FROM sessions WHERE agent_id=c.agent_id AND
                (instr(lower(session_name),?2) OR instr(lower(launch_title),?2))
        )
    )
    UNION ALL
    SELECT NULL, first_recorded_at, harness, session_id FROM sessions
    WHERE agent_id IS NULL AND ?1 IS NULL AND (
        ?2='' OR instr(lower(session_name),?2) OR instr(lower(launch_title),?2)
    )";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    sessions: Vec<Group>,
    page: usize,
    page_size: usize,
    total: usize,
    total_pages: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<Identity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memo: Option<String>,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    harness: Option<String>,
    first_recorded_at: u64,
    records: Vec<Session>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    harness: String,
    session_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
    harness: String,
    cwd: Option<String>,
    session_name: Option<String>,
    display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_title: Option<String>,
    first_recorded_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_options: Option<LaunchOptions>,
}

impl Group {
    fn from_row(row: &Row<'_>, agent_id: Option<String>) -> rusqlite::Result<Self> {
        let harness: Option<String> = row.get(4)?;
        let root =
            harness.clone().zip(row.get(5)?).map(|(harness, session_id)| Identity { harness, session_id });
        Ok(Self {
            agent_id,
            root,
            harness,
            first_recorded_at: row.get(1)?,
            title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            memo: row.get(3)?,
            records: Vec::new(),
        })
    }

    fn finish(&mut self) {
        if self.harness.is_none() {
            self.harness = self.records.first().map(|record| record.harness.clone());
        }
        if self.title.trim().is_empty() {
            let first_launch = self
                .records
                .iter()
                .filter_map(|r| Some((r.first_recorded_at, valid_text(r.launch_title.as_deref())?)))
                .min_by_key(|(time, _)| *time);
            self.title = first_launch
                .map(|(_, title)| title)
                .or_else(|| self.records.iter().max_by_key(|r| r.first_recorded_at).map(|r| r.display_name.as_str()))
                .or(self.agent_id.as_deref())
                .unwrap_or_default()
                .to_owned();
        }
    }
}

fn read_page(db: &mut Connection, query: HistoryQuery) -> Result<Page> {
    // Count and fetch from the same snapshot. Clamp before multiplying user-supplied page numbers.
    let tx = db.transaction()?;
    let search = query.q.as_deref().unwrap_or_default().trim().to_ascii_lowercase();
    let total: usize = if let Some(id) = &query.agent_id {
        tx.query_row("SELECT count(*) FROM agents WHERE agent_id=?", [id], |r| r.get(0))?
    } else if search.is_empty() {
        tx.query_row(
            "SELECT (SELECT count(*) FROM agents) + (SELECT count(*) FROM sessions WHERE agent_id IS NULL)",
            [],
            |r| r.get(0),
        )?
    } else {
        tx.prepare_cached(&format!("SELECT count(*) FROM ({DIRECTORY})"))?
            .query_row(params![query.agent_id, search], |r| r.get(0))?
    };
    let total_pages = total.div_ceil(PAGE_SIZE).max(1);
    let page = query.page.unwrap_or(1).clamp(1, total_pages);
    let mut sessions = Vec::<Group>::with_capacity(total.min(PAGE_SIZE));
    if total != 0 {
        // Limit directory entries before joining their members. The rowid tie-breaker preserves
        // original member insertion order, including simultaneous registrations and imported forks.
        let mut statement = tx.prepare_cached(&format!(
            "
            WITH page AS ({DIRECTORY}
                ORDER BY first_recorded_at DESC, agent_id, harness, session_id LIMIT ?3 OFFSET ?4)
            SELECT p.agent_id, p.first_recorded_at, c.title, c.memo, c.root_harness, c.root_session_id,
                   s.session_id, s.harness, s.cwd, s.session_name, s.launch_title, s.first_recorded_at,
                   s.session_file, s.source_task_id, s.launch_options
            FROM page p LEFT JOIN agents c ON c.agent_id=p.agent_id
            LEFT JOIN sessions s ON s.agent_id=p.agent_id OR
                (p.agent_id IS NULL AND s.harness=p.harness AND s.session_id=p.session_id)
            ORDER BY p.first_recorded_at DESC, p.agent_id, p.harness, p.session_id, s.rowid"
        ))?;
        let mut rows = statement.query(params![query.agent_id, search, PAGE_SIZE, (page - 1) * PAGE_SIZE])?;
        while let Some(row) = rows.next()? {
            let id = row.get_ref(0)?.as_str_or_null()?;
            if id.is_none() || sessions.last().is_none_or(|group| group.agent_id.as_deref() != id) {
                sessions.push(Group::from_row(row, id.map(str::to_owned))?);
            }
            let Some(session_id) = row.get::<_, Option<String>>(6)? else { continue };
            let session_name: Option<String> = row.get(9)?;
            let launch_title: Option<String> = row.get(10)?;
            let display_name = display_name(&session_id, session_name.as_deref(), launch_title.as_deref()).to_owned();
            sessions.last_mut().expect("group precedes members").records.push(Session {
                session_id,
                session_name,
                display_name,
                launch_title,
                harness: row.get(7)?,
                cwd: row.get(8)?,
                first_recorded_at: row.get(11)?,
                session_file: row.get(12)?,
                source_task_id: row.get(13)?,
                launch_options: row.get_ref(14)?.as_str_or_null()?.map(serde_json::from_str).transpose()?,
            });
        }
    }
    tx.commit()?;
    for group in &mut sessions {
        group.finish();
    }
    Ok(Page { sessions, page, page_size: PAGE_SIZE, total, total_pages })
}

pub(crate) async fn get_history(state: &AppState, mut query: HistoryQuery) -> Result<Page, Error> {
    if query.agent_id.is_some() {
        query.q = None;
    }
    state
        .history
        .db
        .call(move |db| read_page(db, query))
        .await
        .map_err(|error| Error::Internal("history-unreadable", format!("读取历史会话失败：{error}")))
}
