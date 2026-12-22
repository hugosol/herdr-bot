"""Exercise the offline migration on isolated version 4 installations."""

from contextlib import closing
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import unittest


COMMAND = Path(__file__).resolve().with_name('migrate-pi-argonauts.py')
SCHEMA = (COMMAND.parents[1] / 'backend/database/schema.sql').read_text('utf-8')
OLD = 'hugosol/herdr-bot'
NEW = 'hugosol/pi-argonauts'
TESTER = 'hugosol/herdr-bot-tester'
NEW_TESTER = 'hugosol/pi-argonauts-tester'


def put(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(value if isinstance(value, str) else json.dumps(value), encoding='utf-8')
    return path


def get(path):
    return json.loads(path.read_bytes())


class Migration(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name).resolve()
        self.root = self.folder / 'pi-argonauts'
        self.tester = self.folder / 'pi-argonauts-tester'
        self.tester.mkdir()
        self.data = self.root / '.data'
        self.data.mkdir(parents=True)
        self.main = put(self.root / 'pi-argonauts.toml', 'local_file = "config.toml"\n[core.roots]\n'
                        'project = "."\ndata = "${core.roots.project}/.data"\n')
        self.old_main = self.root / 'herdr-bot.toml'
        self.old = self.data / 'herdr-bot.db'
        self.new = self.data / 'pi-argonauts.db'
        self.cwd = str(self.folder / 'herdr-bot' / 'backend')
        with closing(sqlite3.connect(self.old)) as db, db:
            db.executescript(SCHEMA)
            db.execute('INSERT INTO agents VALUES (?,?,?,?,?,?)', ('a', OLD, TESTER, 'omp', 's', 11))
            db.execute('INSERT INTO sessions VALUES (?,?,?,?,?,?,?,?,?,?,?)', (
                'omp', 's', 'a', self.cwd, OLD, TESTER, 'old.jsonl', None, OLD,
                json.dumps({'dockId': OLD, 'input': OLD, 'trigger': {'dockId': OLD}, 'quickTitle': TESTER}), 12))
            db.execute('INSERT INTO inner_agents VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)', (
                'console', 24, 23, 'run', 'legacy', 'manager', OLD, TESTER, self.cwd, 'm', 'high', 't',
                'incompatible Console payload', OLD, 13))

    def cli(self, *args, fails=False):
        result = subprocess.run([sys.executable, '-X', 'utf8', str(COMMAND), '--root', '.', *args],
                                cwd=self.root, capture_output=True, encoding='utf-8', timeout=10)
        self.assertEqual(result.returncode, int(fails), result.stdout + result.stderr)
        return result.stderr if fails else result.stdout

    def snapshot(self):
        return {p.relative_to(self.folder): (p.read_bytes(), p.stat().st_mtime_ns) if p.is_file() else None
                for p in self.folder.rglob('*')}

    def test_history_bindings_backup_and_repeat(self):
        windows_path = str(self.folder / 'herdr-bot-tester').replace('/', '\\') + '\\'
        registry = put(self.data / 'docks.json', {'docks': [
            {'id': OLD, 'path': (self.folder / 'herdr-bot').as_posix()},
            {'id': TESTER, 'path': windows_path},
            {'id': OLD + '-archive', 'path': 'Z:/archives/herdr-bot'},
        ]})
        local = put(self.root / 'config.toml', f'[core.agent_host.implementations.app.config]\nworkspace_name = "{OLD}"\n')
        frozen = put(self.data / 'workflow-runs/r/run.json', {'dockBindings': {OLD: self.cwd}, 'managerDockId': OLD})
        report = put(self.data / 'session-history.chief-reports.jsonl', {'body': OLD, 'dockId': OLD})
        native = put(self.data / 'pi-durable-native/a/conversation.sqlite', 'untouched native history')
        before = self.snapshot()
        preview = self.cli()
        for expected in (str(self.data), str(self.tester).replace('/', '\\'), NEW, NEW_TESTER,
                         '1 sessions.launch_options', '1 inner_agents.dock_id'):
            self.assertIn(expected, preview)
        self.assertEqual(before, self.snapshot())
        self.cli('--apply')
        self.assertFalse(self.old.exists())
        self.assertEqual(get(registry)['docks'], [
            {'id': NEW, 'path': self.root.as_posix()},
            {'id': NEW_TESTER, 'path': str(self.tester).replace('/', '\\') + '\\'},
            {'id': OLD + '-archive', 'path': 'Z:/archives/herdr-bot'},
        ])
        backup, = self.data.glob('pre-adr0035-*')
        self.assertEqual((backup / '.data/docks.json').read_bytes(), before[registry.relative_to(self.folder)][0])
        with closing(sqlite3.connect(backup / self.old.name)) as original, closing(sqlite3.connect(self.new)) as db:
            self.assertEqual(original.execute('PRAGMA integrity_check').fetchone(), ('ok',))
            self.assertEqual(json.loads(original.execute('SELECT launch_options FROM sessions').fetchone()[0])['dockId'], OLD)
            self.assertEqual(original.execute('SELECT dock_id FROM inner_agents').fetchone(), (TESTER,))
            self.assertEqual(db.execute('PRAGMA user_version').fetchone(), (4,))
            self.assertEqual(db.execute('SELECT * FROM agents').fetchone(), ('a', OLD, TESTER, 'omp', 's', 11))
            session = db.execute('SELECT * FROM sessions').fetchone()
            self.assertEqual(session[:9], ('omp', 's', 'a', self.cwd, OLD, TESTER, 'old.jsonl', None, OLD))
            self.assertEqual(json.loads(session[9]), {'dockId': NEW, 'input': OLD, 'trigger': {'dockId': OLD}, 'quickTitle': TESTER})
            self.assertEqual(db.execute('SELECT * FROM inner_agents').fetchone(), (
                'console', 24, 23, 'run', 'legacy', 'manager', OLD, NEW_TESTER, self.cwd, 'm', 'high', 't',
                'incompatible Console payload', OLD, 13))
        after = self.snapshot()
        for path in (local, frozen, report, native):
            self.assertEqual(before[path.relative_to(self.folder)], after[path.relative_to(self.folder)])
        self.assertIn('No changes', self.cli())
        self.cli('--apply')
        self.assertEqual(after, self.snapshot())

    def test_configured_locations_and_structural_references(self):
        data = self.folder / 'runtime space'
        self.data.rename(data)
        self.main.unlink()
        main = put(self.old_main, 'local_file = "settings/config.toml"\n[core.roots]\nproject = "."\n'
                   '[scheduler]\nmap_directory = "${core.roots.meta_data}/maps"\n')
        local = put(self.root / 'settings/config.toml', '[core.roots]\ndata = "../../runtime space"\n'
                    'meta_data = "../definitions"\n[tasks]\nstorage_file = "../shared/custom.json"\n'
                    '[suites]\ndirectory = "${core.roots.meta_data}/packages"\n')
        main_bytes, local_bytes = main.read_bytes(), local.read_bytes()
        definitions = self.root / 'definitions'
        task = {'id': OLD, 'defaultDock': TESTER, 'prompt': OLD, 'name': TESTER}
        tasks = [put(path, {'tasks': [task]}) for path in (
            self.root / 'shared/custom.json', definitions / 'packages/suite/tasks.json')]
        ignored = put(self.root / 'meta-data/tasks.json', {'tasks': [task]})
        mapping = put(definitions / 'maps/a.json', {
            'default_dock': TESTER, 'title': OLD, 'nodes': {OLD: {'dock': OLD, 'input': TESTER,
                'input_rule': [{'type': 'file', 'dock_id': TESTER, 'id': OLD, 'path': OLD}]}}})
        action = {'type': 'call_bot', 'dock_id': OLD, 'input': OLD, 'parameters': {'dock_id': OLD},
                  'file_inputs': [{'id': OLD, 'dock_id': TESTER, 'path': OLD}]}
        trigger = put(self.root / 'meta-data/triggers.json', [{'action': action, 'fallbacks': [{'action': action}]}])
        inactive = put(definitions / 'triggers.json', [{'action': action}])
        custom = str(self.folder / 'outside' / 'my-fork')
        registry = put(data / 'docks.json', {'docks': [{'id': OLD, 'path': custom}]})
        before = self.snapshot()
        self.assertIn(str(data), self.cli())
        self.assertEqual(self.snapshot(), before)
        self.cli('--apply')
        self.assertEqual(self.main.read_bytes(), main_bytes)
        self.assertFalse(self.old_main.exists())
        self.assertEqual(local.read_bytes(), local_bytes)
        self.assertTrue((data / self.new.name).is_file())
        self.assertFalse(self.data.exists())
        self.assertEqual(get(registry), {'docks': [{'id': NEW, 'path': custom}]})
        self.assertEqual(get(ignored), {'tasks': [task]})
        for path in tasks:
            self.assertEqual(get(path), {'tasks': [dict(task, defaultDock=NEW_TESTER)]})
        self.assertEqual(get(mapping), {'default_dock': NEW_TESTER, 'title': OLD, 'nodes': {OLD: {
            'dock': NEW, 'input': TESTER, 'input_rule': [{'type': 'file', 'dock_id': NEW_TESTER, 'id': OLD, 'path': OLD}]}}})
        migrated = dict(action, dock_id=NEW, file_inputs=[{'id': OLD, 'dock_id': NEW_TESTER, 'path': OLD}])
        self.assertEqual(get(trigger), [{'action': migrated, 'fallbacks': [{'action': migrated}]}])
        self.assertEqual(get(inactive), [{'action': action}])
        self.assertIn('No changes', self.cli())

    def test_no_local_file_means_no_implicit_override(self):
        put(self.main, '[core.roots]\nproject = "source"\nmeta_data = "elsewhere"\n')
        put(self.root / 'config.toml', '[core.roots]\ndata = "unrelated"\n')
        decoy = self.root / 'unrelated/herdr-bot.db'
        decoy.parent.mkdir()
        shutil.copyfile(self.old, decoy)
        original = decoy.read_bytes()
        actual = put(self.root / 'meta-data/tasks.json', {'tasks': [{'defaultDock': OLD}]})
        unused = put(self.root / 'elsewhere/tasks.json', {'tasks': [{'defaultDock': OLD}]})
        self.cli('--apply')
        self.assertTrue(self.new.is_file())
        self.assertEqual(decoy.read_bytes(), original)
        self.assertEqual(get(actual)['tasks'][0]['defaultDock'], NEW)
        self.assertEqual(get(unused)['tasks'][0]['defaultDock'], OLD)

    def test_only_explicit_local_selection_material_changes(self):
        external = self.folder / 'external'
        put(self.data / 'docks.json', {'docks': [{'id': 'local', 'path': str(self.root)},
                                                {'id': 'outside', 'path': str(external)}]})
        put(self.root / 'meta-data/workflow-maps/pick.json', {'nodes': {key: {
            'dock': {'type': 'dynamic', 'input_id': 'choice'},
            'input_rule': [{'type': 'file', 'id': 'choice', 'path': 'pick.json', 'dock_id': key}]}
            for key in ('local', 'outside')}})
        payload = {'dock_id': OLD, 'nested': {'dock_id': OLD}}
        selection = put(self.root / 'pick.json', payload)
        other = put(external / 'pick.json', payload)
        self.cli('--apply')
        self.assertEqual(get(selection), dict(payload, dock_id=NEW))
        self.assertEqual(get(other), payload)

    def test_selection_binding_with_parent_components_cannot_escape_the_installation(self):
        outside = self.folder / "private"
        put(self.data / "docks.json", {"docks": [{"id": "other", "path": str(self.root / ".." / "private")}]})
        put(self.root / "meta-data/workflow-maps/input.json", {"nodes": {"A": {
            "dock": {"type": "dynamic", "input_id": "source"},
            "input_rule": [{"type": "file", "id": "source", "dock_id": "other", "path": "location.json"}]}}})
        target = put(outside / "location.json", {"dock_id": OLD})
        self.cli("--apply")
        self.assertEqual(get(target), {"dock_id": OLD})

    def test_release_overlay_archives_only_equivalent_defaults(self):
        old = put(self.old_main, '# old shipped defaults\n' + self.main.read_text('utf-8'))
        expected = old.read_bytes()
        shipped = self.main.read_bytes()
        self.assertIn('backup only', self.cli())
        self.cli('--apply')
        self.assertFalse(old.exists())
        backup, = self.data.glob('pre-adr0035-*')
        self.assertEqual((backup / old.name).read_bytes(), expected)
        self.assertEqual(self.main.read_bytes(), shipped)
        self.assertIn('No changes', self.cli())

    def test_conflicts_stop_before_backup_or_writes(self):
        registry = self.data / 'docks.json'
        put(self.root / 'meta-data/tasks.json', {'tasks': [{'defaultDock': OLD}]})
        for path, value, reason in (
            (self.old_main, '[core.roots]\ndata="elsewhere"', 'herdr-bot.toml'),
            (self.new, 'not the source database', 'pi-argonauts.db'),
            (Path(str(self.new) + '-wal'), 'orphan sidecar', 'pi-argonauts.db-wal'),
            (registry, {'docks': [{'id': key, 'path': 'A'} for key in (NEW, OLD)]}, NEW),
            (registry, {'docks': [{'id': key, 'path': 'A'} for key in (TESTER, NEW_TESTER)]}, NEW_TESTER),
            (registry, '{"docks":[], "docks":[]}', 'duplicate JSON key'),
        ):
            with self.subTest(path=path, reason=reason):
                put(path, value)
                before = self.snapshot()
                self.assertIn(reason, self.cli('--apply', fails=True))
                self.assertEqual(before, self.snapshot())
                path.unlink()

    def test_preflight_rejects_incompatible_database_or_ambiguous_launch(self):
        self.main.rename(self.old_main)
        for sql, reason in (('PRAGMA user_version = 3', 'version 4'), ('PRAGMA user_version = 5', 'version 4'),
                            ('''PRAGMA user_version = 4; UPDATE sessions SET launch_options='{"dockId":"a","dockId":"b"}' ''',
                             'sessions row')):
            with self.subTest(sql=sql):
                with closing(sqlite3.connect(self.old)) as db, db:
                    db.executescript(sql)
                before = self.snapshot()
                self.assertIn(reason, self.cli('--apply', fails=True))
                self.assertEqual(before, self.snapshot())

    def test_committed_wal_pages_survive_preview_backup_and_rename(self):
        staging = self.folder / 'wal-source.db'
        self.old.rename(staging)
        with closing(sqlite3.connect(staging)) as db:
            self.assertEqual(db.execute('PRAGMA journal_mode=WAL').fetchone(), ('wal',))
            db.execute('UPDATE agents SET memo=?', ('last commit',))
            db.commit()
            for suffix in ('', '-wal'):
                shutil.copyfile(str(staging) + suffix, str(self.old) + suffix)
        before = self.snapshot()
        self.cli()
        self.assertEqual(before, self.snapshot())
        self.cli('--apply')
        backup, = self.data.glob('pre-adr0035-*')
        for path in (backup / self.old.name, self.new):
            with closing(sqlite3.connect(path)) as db:
                self.assertEqual(db.execute('SELECT memo FROM agents').fetchone(), ('last commit',))
        self.assertIn('No changes', self.cli())

    def test_resume_after_database_was_already_renamed(self):
        self.old.rename(self.new)
        self.cli('--apply')
        with closing(sqlite3.connect(self.new)) as db:
            self.assertEqual(db.execute('SELECT dock_id FROM inner_agents').fetchone(), (NEW_TESTER,))
        self.assertIn('No changes', self.cli())


if __name__ == '__main__':
    unittest.main()
