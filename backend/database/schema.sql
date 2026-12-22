CREATE TABLE chats (
    chat_id TEXT PRIMARY KEY,
    title TEXT,
    memo TEXT,
    root_agent_type TEXT,
    root_session_id TEXT,
    first_recorded_at INTEGER NOT NULL,
    UNIQUE (root_agent_type, root_session_id)
) STRICT;

CREATE TABLE sessions (
    agent_type TEXT NOT NULL,
    session_id TEXT NOT NULL,
    chat_id TEXT REFERENCES chats(chat_id),
    cwd TEXT,
    session_name TEXT,
    launch_title TEXT,
    session_file TEXT,
    startup_identity_path TEXT,
    source_task_id TEXT,
    launch_options TEXT,
    first_recorded_at INTEGER NOT NULL,
    PRIMARY KEY (agent_type, session_id)
) STRICT;

CREATE INDEX chats_by_time ON chats(first_recorded_at DESC, chat_id);
CREATE INDEX sessions_by_chat ON sessions(chat_id);
CREATE INDEX ungrouped_by_time ON sessions(first_recorded_at DESC, agent_type, session_id)
    WHERE chat_id IS NULL;

CREATE TABLE inner_chats (
    chat_id TEXT PRIMARY KEY,
    conversation_id INTEGER NOT NULL,
    anchor_conversation_id INTEGER,
    launch_run_id TEXT,
    runtime_kind TEXT NOT NULL,
    purpose TEXT,
    name TEXT NOT NULL,
    zone_id TEXT NOT NULL,
    cwd TEXT NOT NULL,
    model TEXT NOT NULL,
    thinking TEXT NOT NULL,
    source_task_id TEXT,
    launch_options TEXT,
    instructions TEXT,
    first_recorded_at INTEGER NOT NULL
) STRICT;

CREATE INDEX inner_chats_by_time ON inner_chats(first_recorded_at DESC, chat_id);

PRAGMA user_version = 2;
