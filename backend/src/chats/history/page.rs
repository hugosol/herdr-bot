use anyhow::Result;
use rusqlite::{Connection, Row, params};
use serde::Serialize;

use super::{AppState, HistoryQuery, LaunchOptions, display_name, valid_text};
use crate::chats::Error;

const PAGE_SIZE: usize = 50;

// A match selects the whole group. Never search display-name fallbacks: those can be IDs.
const DIRECTORY: &str = "
    SELECT chat_id, first_recorded_at, NULL AS agent_type, NULL AS session_id FROM chats AS c
    WHERE (?1 IS NULL OR chat_id=?1) AND (
        ?2='' OR instr(lower(title),?2) OR instr(lower(memo),?2) OR EXISTS (
            SELECT 1 FROM sessions WHERE chat_id=c.chat_id AND
                (instr(lower(session_name),?2) OR instr(lower(launch_title),?2))
        )
    )
    UNION ALL
    SELECT NULL, first_recorded_at, agent_type, session_id FROM sessions
    WHERE chat_id IS NULL AND ?1 IS NULL AND (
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
    chat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<Identity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memo: Option<String>,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_type: Option<String>,
    first_recorded_at: u64,
    records: Vec<Session>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    agent_type: String,
    session_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
    agent_type: String,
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
    fn from_row(row: &Row<'_>, chat_id: Option<String>) -> rusqlite::Result<Self> {
        let agent_type: Option<String> = row.get(4)?;
        let root =
            agent_type.clone().zip(row.get(5)?).map(|(agent_type, session_id)| Identity { agent_type, session_id });
        Ok(Self {
            chat_id,
            root,
            agent_type,
            first_recorded_at: row.get(1)?,
            title: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            memo: row.get(3)?,
            records: Vec::new(),
        })
    }

    fn finish(&mut self) {
        if self.agent_type.is_none() {
            self.agent_type = self.records.first().map(|record| record.agent_type.clone());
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
                .or(self.chat_id.as_deref())
                .unwrap_or_default()
                .to_owned();
        }
    }
}

fn read_page(db: &mut Connection, query: HistoryQuery) -> Result<Page> {
    // Count and fetch from the same snapshot. Clamp before multiplying user-supplied page numbers.
    let tx = db.transaction()?;
    let search = query.q.as_deref().unwrap_or_default().trim().to_ascii_lowercase();
    let total: usize = if let Some(id) = &query.chat_id {
        tx.query_row("SELECT count(*) FROM chats WHERE chat_id=?", [id], |r| r.get(0))?
    } else if search.is_empty() {
        tx.query_row(
            "SELECT (SELECT count(*) FROM chats) + (SELECT count(*) FROM sessions WHERE chat_id IS NULL)",
            [],
            |r| r.get(0),
        )?
    } else {
        tx.prepare_cached(&format!("SELECT count(*) FROM ({DIRECTORY})"))?
            .query_row(params![query.chat_id, search], |r| r.get(0))?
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
                ORDER BY first_recorded_at DESC, chat_id, agent_type, session_id LIMIT ?3 OFFSET ?4)
            SELECT p.chat_id, p.first_recorded_at, c.title, c.memo, c.root_agent_type, c.root_session_id,
                   s.session_id, s.agent_type, s.cwd, s.session_name, s.launch_title, s.first_recorded_at,
                   s.session_file, s.source_task_id, s.launch_options
            FROM page p LEFT JOIN chats c ON c.chat_id=p.chat_id
            LEFT JOIN sessions s ON s.chat_id=p.chat_id OR
                (p.chat_id IS NULL AND s.agent_type=p.agent_type AND s.session_id=p.session_id)
            ORDER BY p.first_recorded_at DESC, p.chat_id, p.agent_type, p.session_id, s.rowid"
        ))?;
        let mut rows = statement.query(params![query.chat_id, search, PAGE_SIZE, (page - 1) * PAGE_SIZE])?;
        while let Some(row) = rows.next()? {
            let id = row.get_ref(0)?.as_str_or_null()?;
            if id.is_none() || sessions.last().is_none_or(|group| group.chat_id.as_deref() != id) {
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
                agent_type: row.get(7)?,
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
    if query.chat_id.is_some() {
        query.q = None;
    }
    state
        .history
        .db
        .call(move |db| read_page(db, query))
        .await
        .map_err(|error| Error::Internal("history-unreadable", format!("读取历史会话失败：{error}")))
}
