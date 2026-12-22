-- scripts/migrate-agents.py converts launch_options before committing this transaction.
ALTER TABLE chats RENAME TO agents;
ALTER TABLE agents RENAME COLUMN chat_id TO agent_id;
ALTER TABLE agents RENAME COLUMN root_agent_type TO root_harness;
ALTER TABLE sessions RENAME COLUMN chat_id TO agent_id;
ALTER TABLE sessions RENAME COLUMN agent_type TO harness;
ALTER TABLE inner_chats RENAME TO inner_agents;
ALTER TABLE inner_agents RENAME COLUMN chat_id TO agent_id;

DROP INDEX chats_by_time;
DROP INDEX sessions_by_chat;
DROP INDEX inner_chats_by_time;
CREATE INDEX agents_by_time ON agents(first_recorded_at DESC, agent_id);
CREATE INDEX sessions_by_agent ON sessions(agent_id);
CREATE INDEX inner_agents_by_time ON inner_agents(first_recorded_at DESC, agent_id);

PRAGMA user_version = 3;
