-- scripts/migrate-docks.py converts launch_options in the same transaction.
ALTER TABLE inner_agents RENAME COLUMN zone_id TO dock_id;
PRAGMA user_version = 4;
