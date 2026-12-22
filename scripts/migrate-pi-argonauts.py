"""Offline Pi-Argonauts migration (ADR 0035). Stop all writers and move the repositories first."""

import argparse
from contextlib import closing
from dataclasses import dataclass
import json
import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import sqlite3
import stat
import sys
import tempfile
import tomllib
from types import MappingProxyType


DOCK_IDS = MappingProxyType({
    'hugosol/herdr-bot': 'hugosol/pi-argonauts',
    'hugosol/herdr-bot-tester': 'hugosol/pi-argonauts-tester',
})


@dataclass(frozen=True)
class FileEdit:
    source: Path
    target: Path | None  # An identical old defaults file goes to the backup only.
    content: bytes | None = None


@dataclass(frozen=True)
class DatabaseEdit:
    source: Path
    target: Path
    sessions: list[tuple[str, int]]
    inner_agents: int


def checked(path):
    path = Path(os.path.abspath(path))
    for part in (*reversed(path.parents), path):
        try:
            info = part.lstat()
        except FileNotFoundError:
            break
        if stat.S_ISLNK(info.st_mode) or getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f'link or reparse point: {part}')
    return path


def configuration(root, edits):
    old = checked(root / 'herdr-bot.toml')
    new = checked(root / 'pi-argonauts.toml')

    def read(path):
        try:
            return tomllib.loads(path.read_text('utf-8-sig'))
        except ValueError as error:
            raise ValueError(f'{path}: {error}') from error

    main = read(new if new.exists() else old)
    if old.exists():
        if new.exists() and read(old) != main:
            raise ValueError(f'{old} and {new} differ. Reconcile local settings in config.toml, '
                             'then move the old defaults outside the installation and preview again.')
        edits.append(FileEdit(old, None if new.exists() else new))
    sources = [(main, root)]
    if 'local_file' in main:
        local_file = main['local_file']
        if not isinstance(local_file, str) or not local_file:
            raise ValueError('invalid local_file in main configuration')
        local = checked(root / local_file)
        if local in (old, new):
            raise ValueError(f'local_file conflicts with main configuration: {local}')
        if local.exists():
            sources.insert(0, (read(local), local.parent))

    def setting(key, default=None):
        for table, base in sources:
            for part in key.split('.'):
                if not isinstance(table, dict) or part not in table:
                    break
                table = table[part]
            else:
                return table, base
        return default, root

    def locate(key, default=None, chain=()):
        value, base = setting(key, default)
        if not isinstance(value, str) or not value or key in chain:
            raise ValueError(f'invalid or cyclic configuration path: {key}')
        match = re.fullmatch(r'\$\{([^}]+)\}(?:[/\\](.*))?', value)
        if match:
            base = locate(match[1], chain=(*chain, key))
            value = match[2] or ''
        if '${' in value:
            raise ValueError(f'unresolved configuration path: {key}')
        return checked(base / value)

    data = locate('core.roots.data', '.data')
    print(f'Data: {data}')
    files = {data / 'docks.json': 'registry',
             locate('tasks.storage_file', 'meta-data/tasks.json'): 'tasks',
             root / 'meta-data/triggers.json': 'triggers'}
    suites = locate('suites.directory', 'meta-data/suites')
    if suites.exists():
        for folder in suites.iterdir():
            if checked(folder).is_dir():
                files[folder / 'tasks.json'] = 'tasks'
    maps = locate('scheduler.map_directory', 'meta-data/workflow-maps')
    if maps.exists():
        for path in maps.iterdir():
            if path.suffix == '.json' and checked(path).is_file():
                files[path] = 'map'
    return data, files


def unique(items):
    result = {}
    for key, value in items:
        if key in result:
            raise ValueError(f'duplicate JSON key: {key}')
        result[key] = value
    return result


def reference(record, key):
    value = record.get(key)
    if isinstance(value, str) and value in DOCK_IDS:
        record[key] = DOCK_IDS[value]
        return True
    return False


def moved_binding(path, old, new):
    # Only a moved checkout qualifies. Never derive a directory from a custom binding.
    trimmed = path.rstrip('/\\')
    leaf = re.split(r'[/\\]', trimmed)[-1]
    if os.path.normcase(leaf) != os.path.normcase(old.split('/')[1]):
        return path
    candidate = trimmed[:-len(leaf)] + new.split('/')[1] + path[len(trimmed):]
    before, after = (Path(p.replace('\\', '/')) for p in (path, candidate))
    if before.is_absolute() and not before.exists() and after.is_dir():
        return candidate
    print(f'Review binding for {new}: cannot verify move of {path}; keeping its current path.')
    return path


def registry(document, bindings):
    changed = False
    for dock in document['docks']:
        old, path = dock['id'], dock['path']
        if not isinstance(old, str) or not old.strip() or not isinstance(path, str) or not path.strip():
            raise ValueError('invalid Dock ID or binding')
        new = DOCK_IDS.get(old, old)
        if new in bindings:
            raise ValueError(f'conflicting Dock registrations for {new}')
        if old != new:
            dock['id'] = new
            dock['path'] = moved_binding(path, old, new)
            print(f'Dock {old} -> {new}: {path} -> {dock["path"]}')
            changed = True
        bindings[new] = Path(os.path.normpath(dock['path'].replace('\\', '/')))
    return changed


def definition(document, kind, root, bindings, selections):
    if kind == 'registry':
        return registry(document, bindings)
    if kind == 'selection':
        return reference(document, 'dock_id')
    changed = False
    if kind == 'tasks':
        for task in document['tasks']:
            changed |= reference(task, 'defaultDock')
    elif kind == 'triggers':
        for trigger in document:
            for step in (trigger, *trigger.get('fallbacks', [])):
                action = step['action']
                changed |= reference(action, 'dock_id')
                for item in action.get('file_inputs', []):
                    changed |= reference(item, 'dock_id')
    elif kind == 'map':
        changed |= reference(document, 'default_dock')
        for node in document['nodes'].values():
            changed |= reference(node, 'dock')
            selector = node.get('dock')
            for rule in node.get('input_rule', []):
                changed |= reference(rule, 'dock_id')
                if not (isinstance(selector, dict) and selector.get("type") == "dynamic"
                        and rule.get("type") == "file" and selector.get("input_id")
                        and selector.get('input_id') == rule.get('id')):
                    continue
                # A Map may select a Dock via a file. Never follow a binding outside this installation.
                directory = bindings.get(rule.get('dock_id'))
                if directory is None or not directory.is_relative_to(root):
                    continue
                relative = PureWindowsPath(rule['path'])
                if relative.anchor or '..' in relative.parts:
                    raise ValueError(f'invalid Dock selector path: {relative}')
                selections.add(directory.joinpath(*relative.parts))
    return changed


def file_plan(root, data, files):
    bindings = {}
    selections = set()

    def plan(path, kind):
        path = checked(path)
        if not path.exists():
            return
        raw = path.read_bytes()
        try:
            document = json.loads(raw, object_pairs_hook=unique)
            if definition(document, kind, root, bindings, selections):
                text = json.dumps(document, ensure_ascii=False, indent=2, allow_nan=False)
                if raw.endswith(b'\n'):
                    text += '\n'
                if b'\r\n' in raw:
                    text = text.replace('\n', '\r\n')
                yield FileEdit(path, path, text.encode('utf-8-sig' if raw.startswith(b'\xef\xbb\xbf') else 'utf-8'))
        except (KeyError, TypeError, AttributeError, ValueError) as error:
            raise ValueError(f'{path}: invalid {kind}: {error}') from error

    for path, kind in files.items():
        yield from plan(path, kind)
    for path in sorted(selections):
        path = checked(path)
        if path in files or not path.is_relative_to(root) or path.is_relative_to(root / ".git") or path.is_relative_to(data):
            raise ValueError(f'Dock selector conflicts with installation data: {path}')
        if any((parent / '.git').exists() for parent in path.parents if parent != root and parent.is_relative_to(root)):
            raise ValueError(f'Dock selector in nested repository: {path}')
        yield from plan(path, 'selection')


def database_copy(data, scratch):
    old, new = (checked(data / name) for name in ('herdr-bot.db', 'pi-argonauts.db'))
    if old.exists() and new.exists():
        raise ValueError(f'conflicting databases: {old} and {new}')
    source = old if old.exists() else new
    if not source.is_file():
        raise ValueError(f'missing database: {old} or {new}')
    # Even a read-only SQLite connection can create -shm. Recover WAL/journal pages privately.
    for suffix in ('', '-wal', '-journal', '-shm'):
        path = checked(data / (source.name + suffix))
        other = checked(data / ((new if source == old else old).name + suffix))
        if other.exists():
            raise ValueError(f'conflicting SQLite file: {other}')
        if suffix != '-shm' and path.exists():
            shutil.copyfile(path, scratch / path.name)
    return source, new


def database_plan(db, source, target):
    version, = db.execute('PRAGMA user_version').fetchone()
    if version != 4:
        raise ValueError(f'{source}: expected database version 4, got {version}; finish earlier upgrades first')
    if db.execute('PRAGMA integrity_check').fetchone() != ('ok',) or db.execute('PRAGMA foreign_key_check').fetchone():
        raise ValueError(f'{source}: database integrity or foreign key failure')
    sessions = []
    for row, text in db.execute('SELECT rowid, launch_options FROM sessions WHERE launch_options IS NOT NULL'):
        try:
            options = json.loads(text, object_pairs_hook=unique)
            if not isinstance(options, dict):
                raise ValueError('expected an object')
            if reference(options, 'dockId'):
                sessions.append((json.dumps(options, ensure_ascii=False, separators=(',', ':'), allow_nan=False), row))
        except ValueError as error:
            raise ValueError(f'{source}: sessions row {row} launch_options: {error}') from error
    count, = db.execute('SELECT count(*) FROM inner_agents WHERE dock_id IN (?, ?)', tuple(DOCK_IDS)).fetchone()
    return DatabaseEdit(source, target, sessions, count)


def replace(path, content):
    stream = tempfile.NamedTemporaryFile(dir=path.parent, delete=False)
    temp = Path(stream.name)
    try:
        with stream:
            stream.write(content)
            stream.flush()
            os.fsync(stream.fileno())
        shutil.copymode(path, temp)
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)


def rename(source, target):
    if target.exists():
        raise ValueError(f'target already exists: {target}')
    source.rename(target)


def apply_plan(root, edits, database, snapshot):
    backup = Path(tempfile.mkdtemp(dir=database.source.parent, prefix='pre-adr0035-'))
    print(f'Backup: {backup}', flush=True)
    saved = {}
    external = {}
    for index, edit in enumerate(edits):
        path = edit.source
        if path.is_relative_to(root):
            relative = path.relative_to(root)
        else:
            relative = Path("external") / str(index) / path.name
            external[str(relative)] = str(path)
        destination = backup / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, destination)
        saved[path] = destination
    if external:
        (backup / "external-paths.json").write_text(json.dumps(external, indent=2), encoding="utf-8")
    with closing(sqlite3.connect(backup / database.source.name)) as copy:
        snapshot.backup(copy)

    written = []
    try:
        with closing(sqlite3.connect(database.source.as_uri() + '?mode=rw', uri=True, timeout=0)) as db, db:
            db.execute('PRAGMA foreign_keys=ON')
            db.execute('BEGIN EXCLUSIVE')
            db.executemany('UPDATE sessions SET launch_options=? WHERE rowid=?', database.sessions)
            if database.inner_agents:
                db.executemany('UPDATE inner_agents SET dock_id=? WHERE dock_id=?',
                               ((new, old) for old, new in DOCK_IDS.items()))
            for edit in edits:
                if edit.target is None:
                    edit.source.unlink()
                elif edit.content is None:
                    rename(edit.source, edit.target)
                else:
                    replace(edit.source, edit.content)
                written.append(edit)
    except BaseException:
        for edit in reversed(written):
            if edit.content is None and edit.target is not None:
                rename(edit.target, edit.source)
            else:
                shutil.copy2(saved[edit.source], edit.source)
        raise
    # The old name continues to block startup until every edit has committed and SQLite has closed.
    if database.source != database.target:
        for suffix in ('-wal', '-journal', '-shm'):
            sidecar = Path(str(database.source) + suffix)
            if sidecar.exists():
                raise ValueError(f'SQLite still has {sidecar}; close all writers and rerun the migration')
        rename(database.source, database.target)


def migrate(root, apply):
    root = root.resolve(strict=True)
    edits = []
    data, files = configuration(root, edits)
    edits.extend(file_plan(root, data, files))
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        source, target = database_copy(data, scratch)
        with closing(sqlite3.connect(scratch / source.name)) as snapshot:
            database = database_plan(snapshot, source, target)
            if not edits and source == target and not database.sessions and not database.inner_agents:
                print('Already migrated. No changes.')
                return
            for edit in edits:
                print(f'Update {edit.source}' if edit.source == edit.target else f'{edit.source} -> {edit.target or "backup only"}')
            print(f'{source} -> {target}: {len(database.sessions)} sessions.launch_options, '
                  f'{database.inner_agents} inner_agents.dock_id')
            if not apply:
                print('Dry run. Stop all writers, verify the paths and back up before using --apply.')
                return
            apply_plan(root, edits, database, snapshot)
    print('Pi-Argonauts migration complete.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--root', type=Path, required=True, help='installation directory, not the data directory')
    parser.add_argument('--apply', action='store_true', help='back up and apply the previewed migration')
    args = parser.parse_args()
    try:
        migrate(args.root, args.apply)
    except (OSError, ValueError, sqlite3.Error) as exc:
        sys.exit(f'Migration failed: {exc}')
