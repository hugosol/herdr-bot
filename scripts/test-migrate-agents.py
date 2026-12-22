"""Drive the offline migration CLI against isolated v2 installations."""

import json
import os
from pathlib import Path
import sqlite3
import stat
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing


COMMAND = Path(__file__).resolve().with_name('migrate-agents.py')
V2 = '''
CREATE TABLE chats (
    chat_id TEXT PRIMARY KEY, title TEXT, memo TEXT, root_agent_type TEXT,
    root_session_id TEXT, first_recorded_at INTEGER NOT NULL,
    UNIQUE (root_agent_type, root_session_id)
) STRICT;
CREATE TABLE sessions (
    agent_type TEXT NOT NULL, session_id TEXT NOT NULL, chat_id TEXT REFERENCES chats(chat_id),
    cwd TEXT, session_name TEXT, launch_title TEXT, session_file TEXT, startup_identity_path TEXT,
    source_task_id TEXT, launch_options TEXT, first_recorded_at INTEGER NOT NULL,
    PRIMARY KEY (agent_type, session_id)
) STRICT;
CREATE INDEX chats_by_time ON chats(first_recorded_at DESC, chat_id);
CREATE INDEX sessions_by_chat ON sessions(chat_id);
CREATE INDEX ungrouped_by_time ON sessions(first_recorded_at DESC, agent_type, session_id) WHERE chat_id IS NULL;
CREATE TABLE inner_chats (
    chat_id TEXT PRIMARY KEY, conversation_id INTEGER NOT NULL, anchor_conversation_id INTEGER,
    launch_run_id TEXT, runtime_kind TEXT NOT NULL, purpose TEXT, name TEXT NOT NULL, zone_id TEXT NOT NULL,
    cwd TEXT NOT NULL, model TEXT NOT NULL, thinking TEXT NOT NULL, source_task_id TEXT,
    launch_options TEXT, instructions TEXT, first_recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX inner_chats_by_time ON inner_chats(first_recorded_at DESC, chat_id);
PRAGMA user_version = 2;
'''
TEXT = 'Chat /api/agent/ {agent} chatId node-chat ${core.chat.toolkit} 聊天'


class Upgrade(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.data = self.root / '.data'
        self.data.mkdir()
        self.db = self.data / 'herdr-bot.db'
        with closing(sqlite3.connect(self.db)) as db, db:
            db.executescript(V2)
            db.execute("INSERT INTO chats VALUES ('chat', 'title', ?, 'omp', 'root', 11)", (TEXT,))
            options = {'agent': 'omp', 'retro': {'chatId': 'chat', 'sessionId': 'root', 'agentType': 'omp'},
                       'trigger': {'prompt': TEXT}, 'chatNameRule': 'retired', 'origin': {'kind': 'delegation', 'id': 'chat'}}
            db.execute('INSERT INTO sessions (agent_type,session_id,chat_id,launch_options,first_recorded_at) '
                       "VALUES ('omp','branch','chat',?,13), ('pi','branch',NULL,NULL,14)", (json.dumps(options),))
            db.execute("INSERT INTO inner_chats VALUES ('chat',44,42,'run','native','chief','Chat','z','cwd',"
                       "'model','low',NULL,?,?,17)", (json.dumps({'agent': 'pi-durable', 'input': TEXT}), TEXT))

    def put(self, relative, content):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if not isinstance(content, str):
            content = json.dumps(content, ensure_ascii=False)
        path.write_text(content, encoding='utf-8')
        return path

    def get(self, relative):
        return json.loads((self.root / relative).read_bytes())

    def snapshot(self):
        return {p.relative_to(self.root): p.read_bytes() for p in self.root.rglob('*') if p.is_file()}

    def invoke(self, *args, success=True):
        result = subprocess.run([sys.executable, '-X', 'utf8', COMMAND, '--root', self.root, *args],
                                capture_output=True, encoding='utf-8', timeout=8, cwd=self.root)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        return result

    def test_offline_upgrade_backup_and_repeat(self):
        self.put('meta-data/tasks.json', {'tasks': [{'id': 'chat', 'name': TEXT, 'agent': 'pi', 'prompt': TEXT}]})
        config = self.put('config.toml', "# core.chat.agents\n[core.chat.agents]\npi = 'pi'\n[core.chat]\ntoolkit='t'\n")
        self.put('.data/pre-adr0032-old/.data/session-history.topology.json', 'not input')
        before = self.snapshot()
        self.invoke()
        self.assertEqual(self.snapshot(), before)
        self.invoke('--apply')
        backup, = [p for p in self.data.glob('pre-adr0032-*') if p.name != 'pre-adr0032-old']
        self.assertEqual((backup / 'config.toml').read_bytes(), before[Path('config.toml')])
        self.assertEqual((backup / 'meta-data/tasks.json').read_bytes(), before[Path('meta-data/tasks.json')])
        with closing(sqlite3.connect(backup / 'herdr-bot.db')) as saved:
            self.assertEqual(saved.execute('PRAGMA user_version').fetchone(), (2,))
            self.assertEqual(saved.execute('SELECT memo FROM chats').fetchone(), (TEXT,))
        self.assertIn('[core.agent.harnesses]', config.read_text('utf-8'))
        self.assertIn('# core.chat.agents', config.read_text('utf-8'))
        self.assertEqual(self.get('meta-data/tasks.json')['tasks'], [{'id': 'chat', 'name': TEXT, 'harness': 'pi', 'prompt': TEXT}])
        with closing(sqlite3.connect(self.db)) as db:
            self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (3,))
            self.assertEqual(db.execute('SELECT * FROM agents').fetchone(), ('chat', 'title', TEXT, 'omp', 'root', 11))
            self.assertEqual(db.execute('SELECT harness,session_id,agent_id,first_recorded_at FROM sessions ORDER BY harness').fetchall(),
                             [('omp', 'branch', 'chat', 13), ('pi', 'branch', None, 14)])
            self.assertEqual(db.execute('PRAGMA foreign_key_list(sessions)').fetchone()[2:5], ('agents', 'agent_id', 'agent_id'))
            self.assertEqual(db.execute('PRAGMA foreign_key_check').fetchall(), [])
            self.assertEqual({r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='index' AND sql IS NOT NULL")},
                             {'agents_by_time', 'sessions_by_agent', 'ungrouped_by_time', 'inner_agents_by_time'})
            options, = db.execute("SELECT launch_options FROM sessions WHERE harness='omp'").fetchone()
            self.assertEqual(json.loads(options), {'harness': 'omp', 'retro': {'agentId': 'chat', 'sessionId': 'root', 'harness': 'omp'},
                             'trigger': {'prompt': TEXT}, 'origin': {'kind': 'delegation', 'id': 'chat'}})
            row = db.execute('SELECT agent_id,conversation_id,anchor_conversation_id,instructions,launch_options FROM inner_agents').fetchone()
            self.assertEqual(row[:4], ('chat', 44, 42, TEXT))
            self.assertEqual(json.loads(row[4]), {'harness': 'pi-durable', 'input': TEXT})
        after = self.snapshot()
        self.invoke('--apply')
        self.assertEqual(self.snapshot(), after)

    def test_structured_definitions_and_receipts(self):
        shared = self.put('herdr-bot.toml', "local_file='cfg/local.toml'\ncore.chat={agents={pi='p'},toolkit='t'}\n[core.roots]\nmeta_data='defs'\n")
        local = self.put('cfg/local.toml', "[core]\nchat.agents.omp='path'\nchat.toolkit='t'\n")
        setup = self.put('setup.toml', "[core.pi.config]\ncore.chat.pi-durable.auth_file='${core.chat.agents.pi}/auth.json'\n")
        options = self.put('defs/task-options.toml', "[[agents]]\nid='omp'\n[[extensions]]\nagent='omp'\nid='omp-node-chat'\n"
                           "label='node-chat'\nentrypoint='${core.chat.toolkit}/entrypoints/omp-auto/node-chat.ts'\n")
        self.put('defs/suites/chat/suite.json', {'name': TEXT, 'harness': 'omp', 'extensions': ['${core.chat.toolkit}/node-chat.ts']})
        self.put('defs/suites/chat/tasks.json', {'tasks': [{'id': 'chat', 'agent': 'omp'}]})
        self.put('meta-data/triggers.json', [{'id': 'chat', 'action': {'type': 'call_bot', 'task_launch': {'agent': 'pi'},
                 'parameters': {'chatId': 'x', 'agent': 'pi'}}, 'fallbacks': [{'on': {'domain': 'chat', 'error': 'AgentStartRejected'},
                 'action': {'type': 'send_message', 'target': {'type': 'chat', 'chat_id': 'chat'}, 'input': TEXT}}]}])
        self.put('.data/session-history.chief.json', {'known': ['chat'], 'retired': [{'creationId': 'c', 'chatId': 'chat'}]})
        self.put('.data/session-history.delegations.json', {'version': 1, 'records': [{'id': 'd', 'chatId': 'chat',
                 'facts': {'task': {'agent': 'pi', 'chatName': 'old'}, 'request': {'chatId': 'parent'}},
                 'creation': {'id': 'l', 'chatId': 'chat', 'agentStartOutcome': 'started'}}, {'facts': {'chiefChatId': 'chat'}}]})
        self.put('.data/session-history.delegations.previews.json', {'previews': {'chat': {'chatNo': 'chat', 'request': {'chatId': 'x'}}}})
        self.put('.data/session-history.chief-reports.receipts.jsonl', '{"chatId":"x"}\n{"chatId":"chat"}\n')
        self.put('.data/workflow-runs/chat/run.json', {'id': 'chat', 'creationId': 'unrelated', 'nodes': {'chat': {'execution': {
                 'agent': 'omp', 'chat': {'chatId': 'chat', 'agentName': 'pi'}, 'launchArgs': [{'agent': 'omp'}]},
                 'failure': {'effects': {'agentStarted': True, 'agentStartOutcome': 'started'}}}}})
        self.put('.data/workflow-runs.launches/chat.json', {'result': {'kind': 'orchestrate', 'chat': {'chatId': 'chat'}}})
        native = '.data/pi-durable-native/'
        old = self.put(native + 'chat-topology.json', {'chats': {'chatId': {'chatId': 'chat', 'parent': {'chatId': 'parent'}}}})
        self.put(native + 'native-launches.json', {'chat': {'chat_id': 'chat', 'root': 'chat'}})
        self.put(native + 'chat/map-launch.json', {'chatId': 'chat', 'launchOptions': {'agent': 'pi-durable'}, 'instructions': TEXT})
        conversation = self.put(native + 'chat/conversation.sqlite', TEXT)
        self.invoke('--apply')
        self.assertIn("core.agent={harnesses={pi='p'},toolkit='t'}", shared.read_text())
        self.assertIn("agent.harnesses.omp='path'", local.read_text())
        self.assertIn("core.agent.pi-durable.auth_file='${core.agent.harnesses.pi}/auth.json'", setup.read_text())
        self.assertEqual(options.read_text(), "[[harnesses]]\nid='omp'\n[[extensions]]\nharness='omp'\nid='omp-node-agent'\n"
                         "label='node-agent'\nentrypoint='${core.agent.toolkit}/entrypoints/omp-auto/node-agent.ts'\n")
        self.assertEqual(self.get('defs/suites/chat/suite.json'), {'name': TEXT, 'harness': 'omp', 'extensions': ['${core.agent.toolkit}/node-agent.ts']})
        self.assertEqual(self.get('defs/suites/chat/tasks.json')['tasks'], [{'id': 'chat', 'harness': 'omp'}])
        trigger, = self.get('meta-data/triggers.json')
        self.assertEqual(trigger['action']['task_launch'], {'harness': 'pi'})
        self.assertEqual(trigger['action']['parameters'], {'chatId': 'x', 'agent': 'pi'})
        self.assertEqual(trigger['fallbacks'], [{'on': {'domain': 'agent', 'error': 'HarnessStartRejected'},
                         'action': {'type': 'send_message', 'target': {'type': 'agent', 'agent_id': 'chat'}, 'input': TEXT}}])
        self.assertEqual(self.get('.data/session-history.chief.json')['retired'], [{'launchId': 'c', 'agentId': 'chat'}])
        records = self.get('.data/session-history.delegations.json')['records']
        self.assertEqual(records, [{'id': 'd', 'agentId': 'chat', 'facts': {'task': {'harness': 'pi'}, 'request': {'agentId': 'parent'}},
                         'launch': {'launchId': 'l', 'agentId': 'chat', 'harnessStartOutcome': 'started'}}, {'facts': {'chiefAgentId': 'chat'}}])
        self.assertEqual(self.get('.data/session-history.delegations.previews.json')['previews']['chat'], {'agentNo': 'chat', 'request': {'agentId': 'x'}})
        receipts = (self.data / 'session-history.chief-reports.receipts.jsonl').read_text().splitlines()
        self.assertEqual([json.loads(line) for line in receipts], [{'agentId': 'x'}, {'agentId': 'chat'}])
        run = self.get('.data/workflow-runs/chat/run.json')
        self.assertEqual(run['creationId'], 'unrelated')
        self.assertEqual(run['nodes']['chat'], {'execution': {'harness': 'omp', 'agent': {'agentId': 'chat', 'agentName': 'pi'},
                         'launchArgs': [{'agent': 'omp'}]}, 'failure': {'effects': {'agentStarted': True, 'harnessStartOutcome': 'started'}}})
        self.assertEqual(self.get('.data/workflow-runs.launches/chat.json')['result']['agent'], {'agentId': 'chat'})
        self.assertFalse(old.exists())
        self.assertEqual(self.get(native + 'agent-topology.json'), {'agents': {'chatId': {'agentId': 'chat', 'parent': {'agentId': 'parent'}}}})
        self.assertEqual(self.get(native + 'native-launches.json'), {'chat': {'agent_id': 'chat', 'root': 'chat'}})
        self.assertEqual(self.get(native + 'chat/map-launch.json'), {'agentId': 'chat', 'launchOptions': {'harness': 'pi-durable'}, 'instructions': TEXT})
        self.assertEqual(conversation.read_text('utf-8'), TEXT)
        after = self.snapshot()
        self.invoke('--apply')
        self.assertEqual(self.snapshot(), after)

    def test_conflict_and_corrupt_history_leave_v2_intact(self):
        path = self.put('meta-data/tasks.json', {'tasks': [{'harness': 'pi', 'agent': 'omp'}]})
        before = self.snapshot()
        self.invoke('--apply', success=False)
        self.assertEqual(self.snapshot(), before)
        path.write_text('{"tasks":[{"agent":"omp"}]}')
        with closing(sqlite3.connect(self.db)) as db, db:
            db.execute("UPDATE inner_chats SET launch_options = '{'")
        self.invoke(success=False)
        self.invoke('--apply', success=False)
        self.assertEqual(self.get('meta-data/tasks.json'), {'tasks': [{'agent': 'omp'}]})
        with closing(sqlite3.connect(self.db)) as db:
            self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (2,))
            self.assertEqual(db.execute('SELECT chat_id FROM chats').fetchone(), ('chat',))
            self.assertEqual(json.loads(db.execute('SELECT launch_options FROM sessions WHERE chat_id IS NOT NULL').fetchone()[0])['agent'], 'omp')

    def test_interrupted_topology_rename_can_resume(self):
        topology = '.data/pi-durable-native/agent-topology.json'
        self.put(topology, {'chats': {'chat': {'chatId': 'chat'}}})
        self.put('meta-data/tasks.json', {'tasks': [{'harness': 'omp'}]})
        self.invoke('--apply')
        self.assertEqual(self.get(topology), {'agents': {'chat': {'agentId': 'chat'}}})
        self.assertEqual(self.get('meta-data/tasks.json'), {'tasks': [{'harness': 'omp'}]})

    def test_unsupported_database_versions_cannot_publish_files(self):
        self.put('meta-data/tasks.json', {'tasks': [{'agent': 'pi'}]})
        for version in (1, 4):
            with closing(sqlite3.connect(self.db)) as db:
                db.execute(f'PRAGMA user_version = {version}')
            before = self.snapshot()
            self.invoke('--apply', success=False)
            self.assertEqual(self.snapshot(), before)

    @unittest.skipUnless(os.name == 'nt', 'Windows read-only attribute prevents replacement')
    def test_failed_publication_restores_files_and_allows_retry(self):
        config = self.put('config.toml', "[core.chat]\ntoolkit='t'\n")
        tasks = self.put('meta-data/tasks.json', {'tasks': [{'agent': 'omp'}]})
        tasks.chmod(stat.S_IREAD)
        try:
            self.invoke('--apply', success=False)
        finally:
            tasks.chmod(stat.S_IWRITE)
        self.assertEqual(config.read_text(), "[core.chat]\ntoolkit='t'\n")
        with closing(sqlite3.connect(self.db)) as db:
            self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (2,))
        self.invoke('--apply')
        self.assertEqual(self.get('meta-data/tasks.json'), {'tasks': [{'harness': 'omp'}]})


if __name__ == '__main__':
    unittest.main()
