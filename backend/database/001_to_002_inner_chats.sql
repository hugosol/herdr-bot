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
