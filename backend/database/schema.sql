CREATE TABLE agents (
    agent_id TEXT PRIMARY KEY,
    title TEXT,
    memo TEXT,
    root_harness TEXT,
    root_session_id TEXT,
    first_recorded_at INTEGER NOT NULL,
    UNIQUE (root_harness, root_session_id)
) STRICT;

CREATE TABLE sessions (
    harness TEXT NOT NULL,
    session_id TEXT NOT NULL,
    agent_id TEXT REFERENCES agents(agent_id),
    cwd TEXT,
    session_name TEXT,
    launch_title TEXT,
    session_file TEXT,
    startup_identity_path TEXT,
    source_task_id TEXT,
    launch_options TEXT,
    first_recorded_at INTEGER NOT NULL,
    PRIMARY KEY (harness, session_id)
) STRICT;

CREATE INDEX agents_by_time ON agents(first_recorded_at DESC, agent_id);
CREATE INDEX sessions_by_agent ON sessions(agent_id);
CREATE INDEX ungrouped_by_time ON sessions(first_recorded_at DESC, harness, session_id)
    WHERE agent_id IS NULL;

CREATE TABLE inner_agents (
    agent_id TEXT PRIMARY KEY,
    conversation_id INTEGER NOT NULL,
    anchor_conversation_id INTEGER,
    launch_run_id TEXT,
    runtime_kind TEXT NOT NULL,
    purpose TEXT,
    name TEXT NOT NULL,
    dock_id TEXT NOT NULL,
    cwd TEXT NOT NULL,
    model TEXT NOT NULL,
    thinking TEXT NOT NULL,
    source_task_id TEXT,
    launch_options TEXT,
    instructions TEXT,
    first_recorded_at INTEGER NOT NULL,
    memo TEXT
) STRICT;

CREATE INDEX inner_agents_by_time ON inner_agents(first_recorded_at DESC, agent_id);

PRAGMA user_version = 5;
