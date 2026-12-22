"""Exercise ADR 0033 through its offline CLI, using only isolated files."""

import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing


COMMAND = Path(__file__).with_name('migrate-docks.py').resolve()


class Upgrade(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.data = self.root / '.data'
        self.data.mkdir()
        self.db = self.data / 'herdr-bot.db'
        with closing(sqlite3.connect(self.db)) as db, db:
            db.executescript('''CREATE TABLE sessions (session_id TEXT PRIMARY KEY, launch_options TEXT);
                CREATE TABLE inner_agents (agent_id TEXT PRIMARY KEY, zone_id TEXT, launch_options TEXT, instructions TEXT);
                PRAGMA user_version = 3;''')
            db.execute('INSERT INTO sessions VALUES (?,?)', ('s', json.dumps({'zoneId': 'me/zone', 'input': 'old zone'})))
            db.execute('INSERT INTO inner_agents VALUES (?,?,?,?)', ('a', 'me/zone', None, 'old zone'))
        self.put('config.toml', '[core.roots]\nzone_parent = "D:/zone"\n')
        self.put('.data/zones.json', {'zones': [{'id': 'me/zone', 'path': 'D:/zone'}]})

    def put(self, name, value):
        path = self.root / name
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(value if isinstance(value, str) else json.dumps(value), encoding='utf-8')
        return path

    def run_cli(self, *args, fails=False):
        result = subprocess.run([sys.executable, str(COMMAND), '--root', str(self.root), *args],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, int(fails), result.stdout + result.stderr)
        return result.stderr if fails else result.stdout

    def snapshot(self):
        return {p.relative_to(self.root): p.read_bytes() for p in self.root.rglob('*') if p.is_file()}

    def test_identity_paths_materials_and_historical_text_survive(self):
        script = self.put('meta-data/scripts/use.ts', 'const work = context.zone;')
        self.put('meta-data/scripts/register-zone.ts', 'fetch("/api/zones"); const x = {zone_id: id};')
        self.put('meta-data/bots/bot.json', {'id': 'register-zone', 'script': 'register-zone.ts'})
        task = self.put('meta-data/tasks.json', {'tasks': [{'id': 'zone', 'defaultZone': 'me/zone', 'prompt': '在 zone 执行'}]})
        trigger = self.put('meta-data/triggers.json', [{'time_zone': 'UTC', 'zone_id': 'me/zone'}])
        material = self.put('.manager-zone/.workflow/run/registered_zone.json', {'zone_id': 'me/zone', 'business': {'zone': 'unknown'}})
        run = self.put('.data/workflow-runs/r/run.json', {'zoneBindings': {'zone': 'D:/zone'}, 'outputs': [
            {'id': 'registered_zone', 'path': str(material)}], 'body': 'zone', 'parameters': {'zone': 'x'}})
        other = self.put('another-repo/registered_zone.json', {'zone_id': 'other'})
        before = self.snapshot()
        self.run_cli()
        self.assertEqual(before, self.snapshot())
        self.run_cli('--apply')
        backup, = self.data.glob('pre-adr0033-*')
        self.assertEqual((backup / '.data/zones.json').read_bytes(), before[Path('.data/zones.json')])
        self.assertFalse((self.data / 'zones.json').exists())
        self.assertEqual(json.loads((self.data / 'docks.json').read_bytes()), {'docks': [{'id': 'me/zone', 'path': 'D:/zone'}]})
        self.assertIn('dock_parent = "D:/zone"', (self.root / 'config.toml').read_text())
        self.assertEqual(json.loads(task.read_bytes())['tasks'][0], {'id': 'zone', 'defaultDock': 'me/zone', 'prompt': '在 Dock 执行'})
        self.assertEqual(json.loads(trigger.read_bytes()), [{'time_zone': 'UTC', 'dock_id': 'me/zone'}])
        self.assertIn('context.dock', script.read_text())
        self.assertIn('/api/docks', script.with_name('register-dock.ts').read_text())
        self.assertEqual(json.loads((self.root / 'meta-data/bots/bot.json').read_bytes()), {'id': 'register-dock', 'script': 'register-dock.ts'})
        moved = self.root / '.manager-dock/.workflow/run/registered_dock.json'
        self.assertEqual(json.loads(moved.read_bytes()), {'dock_id': 'me/zone', 'business': {'zone': 'unknown'}})
        self.assertEqual(json.loads(run.read_bytes()), {'dockBindings': {'zone': 'D:/zone'}, 'outputs': [
            {'id': 'registered_dock', 'path': str(moved)}], 'body': 'zone', 'parameters': {'zone': 'x'}})
        self.assertEqual(other.read_bytes(), before[other.relative_to(self.root)])
        with closing(sqlite3.connect(self.db)) as db:
            self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (4,))
            self.assertEqual(db.execute('SELECT agent_id, dock_id, instructions FROM inner_agents').fetchone(), ('a', 'me/zone', 'old zone'))
            self.assertEqual(json.loads(db.execute('SELECT launch_options FROM sessions').fetchone()[0]), {'dockId': 'me/zone', 'input': 'old zone'})
        after = self.snapshot()
        self.run_cli('--apply')
        self.assertEqual(after, self.snapshot())

    def test_dynamic_selector_only_updates_the_owning_installation(self):
        with tempfile.TemporaryDirectory() as external:
            self.put('.data/zones.json', {'zones': [{'id': 'local', 'path': str(self.root)},
                                                   {'id': 'other', 'path': external}]})
            self.put('meta-data/workflow-maps/input.json', {'nodes': {name: {
                'zone': {'type': 'dynamic', 'input_id': 'source'},
                'input_rule': [{'type': 'file', 'id': 'source', 'path': 'location.json', 'zone_id': name}]}
                for name in ('local', 'other')}})
            selected = self.put('location.json', {'zone_id': 'x', 'payload': {'zone_id': 'y'}})
            other = Path(external) / 'location.json'
            other.write_bytes(selected.read_bytes())
            before = other.read_bytes()
            self.run_cli('--apply')
            self.assertEqual(json.loads(selected.read_bytes()), {'dock_id': 'x', 'payload': {'zone_id': 'y'}})
            self.assertEqual(other.read_bytes(), before)

    def test_preflight_refuses_ambiguous_changes_without_writing(self):
        for path, value in [('.data/docks.json', {}), ('meta-data/scripts/lookup.ts', 'context["zo" + "ne"]'),
                            ('.manager-zone/registered_zone.json', {'zone_id': 'a', 'dock_id': 'b'}),
                            ('meta-data/tasks.json', {'defaultZone': 'x', 'defaultDock': 'y'}),
                            ('config.toml', 'zone_parent="a"\ndock_parent="b"')]:
            with self.subTest(path=path):
                file = self.put(path, value)
                before = self.snapshot()
                self.assertIn(file.name, self.run_cli('--apply', fails=True))
                self.assertEqual(before, self.snapshot())
                file.unlink()

    def test_user_named_output_is_not_the_registration_bot(self):
        rule = {'nodes': {'zone': {'bot_id': 'custom', 'zone': 'example/zone', 'output_rule': [{'id': 'registered_zone'}]}}}
        path = self.put('meta-data/workflow-maps/user.json', rule)
        self.run_cli('--apply')
        node = json.loads(path.read_bytes())['nodes']['zone']
        self.assertEqual(node['dock'], 'example/zone')
        self.assertEqual(node['output_rule'], [{'id': 'registered_zone'}])

    def test_invalid_options_do_not_publish_column_or_version(self):
        with closing(sqlite3.connect(self.db)) as db, db:
            db.execute('UPDATE sessions SET launch_options = ?', ('{"zoneId":"a","dockId":"b"}',))
        before = self.snapshot()
        self.assertIn('sessions row 1', self.run_cli('--apply', fails=True))
        self.assertEqual(before, self.snapshot())

    def test_active_workflow_revisions_keep_business_parameters(self):
        path = self.data / 'pi-durable-native/id/conversation.sqlite'
        path.parent.mkdir(parents=True)
        with closing(sqlite3.connect(path)) as db, db:
            db.executescript('''CREATE TABLE documents(id INTEGER, kind TEXT);
                CREATE TABLE document_revisions(document_id INTEGER, seq INTEGER, kind TEXT, version INTEGER, content TEXT);
                CREATE TABLE tasks(id INTEGER, kind TEXT, record TEXT);
                INSERT INTO documents VALUES(1, '"durable-workflow.state"');''')
            db.execute('INSERT INTO document_revisions VALUES(1,0,\'base\',1,?)', (json.dumps({'deployment': {'version': 4}}),))
            db.execute('INSERT INTO document_revisions VALUES(1,1,\'delta\',1,?)', (json.dumps([
                ['s', ['calls', 'zone', 'origin', 'zoneId'], 'me/zone'], ['s', ['calls', 'zone', 'parameters'], {'zone': 'x'}]]),))
        self.run_cli('--apply')
        with closing(sqlite3.connect(path)) as db:
            self.assertEqual(json.loads(db.execute('SELECT content FROM document_revisions WHERE seq=1').fetchone()[0]), [
                ['s', ['calls', 'zone', 'origin', 'dockId'], 'me/zone'], ['s', ['calls', 'zone', 'parameters'], {'zone': 'x'}]])


if __name__ == '__main__':
    unittest.main()
