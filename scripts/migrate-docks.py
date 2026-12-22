"""Offline ADR 0033 migration. Preview by default; stop all writers before applying."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import stat
import sys
import tempfile
import tomllib
from contextlib import closing
from dataclasses import dataclass


SQL = Path(__file__).resolve().parents[1] / 'backend/database/003_to_004_docks.sql'
FIELDS = {
    'zone', 'zones', 'zone_id', 'zoneId', 'zoneIds', 'zone_name', 'zoneName', 'zone_ids',
    'zoneBindings', 'zone_bindings', 'defaultZone', 'default_zone', 'managerZone', 'managerZoneId',
    'manager_zone_id', 'materialZone', 'materialZoneId', 'material_zone_id', 'executionZoneId',
}
INDEXES = {'nodes', 'agents', 'bots', 'maps', 'calls', 'approvals', 'taskLaunches', 'launches',
           'recordsById', 'previews', 'native-launches', 'zoneBindings', 'dockBindings', 'nodeTitles'}
OPAQUE = {'parameters', 'properties', 'schema', 'body', 'memo', 'messages', 'userInput', 'runInput',
          'instructions', 'cardStyle', 'model', 'environment', 'metadata', 'argumentsSchema'}
PROSE = {'description', 'when', 'input_rule', 'output_rule', 'prompt', 'input', 'title', 'instructions'}
BINDINGS = {'inputs', 'outputs', 'input_rule', 'output_rule', 'inputRule', 'outputRule', 'files', 'materials'}
PATHS = {'path', 'directory', 'outputDirectory', 'mapPath', 'mapFile', 'materialPath', 'filePath', 'outputPath'}


def rename(text):
    return text.replace('Zone', 'Dock').replace('zone', 'dock').replace('ZONE', 'DOCK')


def field(key):
    return rename(key) if key in FIELDS else key


def prose(text):
    text = re.sub(r'(?<![a-zA-Z0-9_./-])(?<!time )(?<!Time )[Zz]one(?![a-zA-Z0-9_/-])', 'Dock', text)
    return re.sub(r'\b(?:zone_id|zoneId|defaultZone|default_zone|registered_zone|register-zone|zone_parent|zones|zoneBindings)\b|context\.zone\b|\.manager-zone\b',
                  lambda m: rename(m[0]), text)


def pairs(items):
    result = {}
    for key, value in items:
        if key in result:
            raise ValueError(f'duplicate JSON key: {key}')
        result[key] = value
    return result


def load(text):
    return json.loads(text, object_pairs_hook=pairs)


def dump(value):
    return json.dumps(value, ensure_ascii=False, separators=(',', ':'), allow_nan=False)


def material_path(value, root):
    path = Path(value)
    local = Path(os.path.abspath(root / path))
    for folder in ('.manager-zone', '.manager-dock'):
        if local.is_relative_to(root / folder):
            return re.sub(r'(?<![^/\\])(?:\.manager-zone(?=[/\\])|registered_zone\.json$)',
                          lambda m: rename(m[0]), value)
    return value


def convert(value, root, *, definition=False, builtin=False, parent='', key='', location='$'):
    if isinstance(value, str):
        if key in PATHS or parent in ('inputs', 'outputs') and key == 'file':
            return material_path(value, root)
        if key == 'script' and value == 'register-zone.ts':
            return 'register-dock.ts'
        if value == 'register-zone' and (key in ('botId', 'bot_id', 'sourceBotId') or
                                         key == 'id' and builtin and parent in ('', 'bots', 'bot', 'record')):
            return 'register-dock'
        if builtin and value == 'registered_zone' and (key in ('node_output_ref', 'input_id', 'inputId', 'nodeOutputRef')
                                                       or key == 'id' and parent in BINDINGS):
            return 'registered_dock'
        if key in ('code', 'error', 'type', 'kind', 'domain', 'stage') and re.fullmatch(r'[\w-]+', value) and 'time-zone' not in value:
            return rename(value)
        if definition and (key in PROSE or builtin and key == 'name'):
            return prose(value)
        return value
    if isinstance(value, list):
        return [convert(v, root, definition=definition, builtin=builtin, parent=parent,
                        key=key, location=f'{location}[{i}]') for i, v in enumerate(value)]
    if not isinstance(value, dict):
        return value
    out = {}
    for name, child in value.items():
        if key in INDEXES:
            target = 'register-dock' if key == 'bots' and name == 'register-zone' else name
            context = 'record'
        else:
            target = field(name)
            context = name
        if target in out:
            raise ValueError(f'{location}.{name}: conflicting fields for {target}')
        if name in OPAQUE and not (definition and name in PROSE) or name in ('zoneBindings', 'dockBindings', 'nodeTitles'):
            out[target] = child
        else:
            out[target] = convert(child, root, definition=definition, builtin=builtin, parent=key,
                                  key=context, location=f'{location}.{name}')
    return out


def record(text, root, kind):
    old = load(text)
    if not isinstance(old, (dict, list)):
        raise ValueError('expected a JSON record')
    if kind in ('material', 'selection'):
        if not isinstance(old, dict) or not isinstance(old.get('zone_id', old.get('dock_id')), str):
            raise ValueError('invalid selection material: expected zone_id or dock_id')
        if 'zone_id' not in old:
            return text
        if 'dock_id' in old:
            raise ValueError('$.zone_id: conflicting fields for dock_id')
        new = {('dock_id' if k == 'zone_id' else k): v for k, v in old.items()}
    else:
        builtin = bool(re.search(r'"(?:script|bot_id|botId)"\s*:\s*"register-(?:zone|dock)(?:\.ts)?"', text))
        if kind == 'runtime' and 'registered_zone.json' in text:
            builtin = True
        new = convert(old, root, definition=kind in ('definition', 'registration'), builtin=builtin,
                      key='native-launches' if kind == 'native-launches' else '')
    if old == new:
        return text
    return (json.dumps(new, ensure_ascii=False, indent=2, allow_nan=False) if '\n' in text else dump(new)) + ('\n' if text.endswith('\n') else '')


def script(text, registration):
    result = []
    for number, line in enumerate(text.splitlines(keepends=True), 1):
        if re.search(r'\bzone_id\b', line) and re.search(r'\bdock_id\b', line):
            raise ValueError(f'line {number}: conflicting selection keys')
        if re.search(r'\b(?:ctx|context)\s*\[\s*(?![\'"`]\w+[\'"`]\s*\])', line):
            raise ValueError(f'line {number}: ambiguous computed context access')
        if registration:
            line = re.sub(r'\b(?:zone|zones|zoneId|zone_id|registerZone|registered_zone)\b', lambda m: rename(m[0]), line)
        line = re.sub(r'\b(?:context|ctx)(?:\??\.zone\b|\[[\'"`]zone[\'"`]\])|/api/zones\b|\bregister-zone\.ts\b|\bzone_id\b(?=[\'\"]?\s*:)|\.zone_id\b',
                      lambda m: rename(m[0]), line)
        if re.search(r'(?<![\w-])(?:zone|zone_id|zoneId|zones|registered_zone)(?![\w-])', line):
            raise ValueError(f'line {number}: ambiguous script reference; resolve before migration')
        result.append(line)
    return ''.join(result)


def config(text):
    tomllib.loads(text)
    updated = re.sub(r'(?m)^(\s*\[?)(zones|(?:core\.(?:roots\.)?)?zone_parent)(?=\s*[.\]=])',
                     lambda m: rename(m[0]), text)
    updated = re.sub(r'\$\{(?:core\.roots\.zone_parent\}|zones\.)', lambda m: rename(m[0]), updated)
    tomllib.loads(updated)
    return updated


def checked(root, path):
    path = Path(os.path.abspath(path))
    if not path.is_relative_to(root):
        raise ValueError(f'outside installation: {path}')
    current = root
    for part in path.relative_to(root).parts:
        current /= part
        try:
            info = current.lstat()
        except FileNotFoundError:
            break
        if stat.S_ISLNK(info.st_mode) or getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f'link or reparse point: {current}')
        if stat.S_ISDIR(info.st_mode) and (current / '.git').exists():
            raise ValueError(f'nested repository: {current}')
    return path


def selection_files(root, data, maps):
    registry = next((p for p in (data / 'zones.json', data / 'docks.json') if checked(root, p).is_file()), None)
    if registry is None:
        return
    entries = load(registry.read_bytes())
    bindings = {e['id']: Path(e['path']) for e in entries.get('zones', entries.get('docks', []))}
    for path in maps:
        definition = load(checked(root, path).read_bytes())
        for node in definition.get('nodes', {}).values():
            selector = node.get('zone', node.get('dock'))
            if not isinstance(selector, dict) or not selector.get('input_id'):
                continue
            for rule in node.get('input_rule', []):
                if rule.get('type') != 'file' or rule.get('id') != selector['input_id']:
                    continue
                location = rule.get('zone_id', rule.get('dock_id'))
                # Omission means the manager's actual location, not the Map default.
                if location not in bindings or not bindings[location].is_relative_to(root):
                    continue
                relative = Path(rule['path'])
                if relative.anchor or '..' in relative.parts:
                    raise ValueError(f'{path}: invalid selection path {relative}')
                yield checked(root, bindings[location] / relative)


def layout(root):
    shared = root / 'herdr-bot.toml'

    def read(path):
        return tomllib.loads(path.read_text('utf-8-sig')) if checked(root, path).exists() else {}

    base = read(shared)
    local = checked(root, root / base.get('local_file', 'config.toml'))
    override = read(local)
    paths = {}

    def locate(key, default):
        for source, folder in ((override, local.parent), (base, root)):
            for part in key.split('.'):
                if part not in source:
                    break
                source = source[part]
            else:
                break
        else:
            source, folder = default, root
        for token, value in paths.items():
            source = source.replace('${core.roots.' + token + '}', str(value))
        if '${' in source:
            raise ValueError(f'unresolved directory: {key}')
        return checked(root, folder / source)

    paths['project'] = locate('core.roots.project', '.')
    meta = paths['meta_data'] = locate('core.roots.meta_data', '${core.roots.project}/meta-data')
    data = paths['data'] = locate('core.roots.data', '${core.roots.project}/.data')
    files = {shared: 'toml', local: 'toml', root / 'setup.toml': 'toml',
             locate('tasks.storage_file', str(meta / 'tasks.json')): 'definition',
             meta / 'triggers.json': 'definition', data / 'zones.json': 'registry', root / 'zones.json': 'registry'}
    maps = list(locate('scheduler.map_directory', str(meta / 'workflow-maps')).glob('*.json'))
    for path in [*maps, *locate('scheduler.bot_directory', str(meta / 'bots')).glob('*.json')]:
        files[path] = 'definition'
    for path in selection_files(root, data, maps):
        if path in files and files[path] != 'selection':
            raise ValueError(f'{path}: selection material conflicts with an installation file')
        files[path] = 'selection'
    for folder in locate('suites.directory', str(meta / 'suites')).glob('*'):
        if checked(root, folder).is_dir():
            files[folder / 'tasks.json'] = 'definition'
            files[folder / 'setup.toml'] = 'toml'
    scripts = checked(root, meta / 'scripts')
    for path in scripts.rglob('*.ts'):
        if 'node_modules' not in path.relative_to(scripts).parts:
            files[path] = 'registration' if path == scripts / 'register-zone.ts' else 'script'
    for path in data.glob('session-history.*.json*'):
        if path.suffix in ('.json', '.jsonl'):
            files[path] = 'runtime'
    native = checked(root, data / 'pi-durable-native')
    files[native / 'native-launches.json'] = 'native-launches'
    files[native / 'agent-topology.json'] = 'runtime'
    for path in native.glob('*/map-launch.json'):
        files[path] = 'runtime'
    for directory in (native / 'native-scripts', data / 'workflow-runs.launches'):
        for path in checked(root, directory).glob('*.json'):
            files[path] = 'runtime'
    for folder in checked(root, data / 'workflow-runs').glob('*'):
        if checked(root, folder).is_dir():
            for name in ('run.json', 'map.json', 'map.frozen.json', 'history.jsonl', 'messages.jsonl', 'durable-launch.json'):
                files[folder / name] = 'runtime'
    materials = checked(root, root / '.manager-zone')
    if materials.exists() and checked(root, root / '.manager-dock').exists():
        raise ValueError(f'{materials}: .manager-dock already exists')
    for directory in (materials, root / '.manager-dock', data / 'node-materials'):
        for path in checked(root, directory).rglob('registered_zone.json'):
            files[path] = 'material'
    return data, files, materials


@dataclass
class Change:
    source: Path
    target: Path
    content: bytes


def plan(root, files):
    targets = {'zones.json': 'docks.json', 'register-zone.ts': 'register-dock.ts',
               'registered_zone.json': 'registered_dock.json'}
    for path, kind in files.items():
        if not checked(root, path).exists():
            continue
        target = path.with_name(targets.get(path.name, path.name)) if kind in ('registry', 'material', 'registration') else path
        if target != path and checked(root, target).exists():
            raise ValueError(f'{path}: target exists: {target}')
        raw = path.read_bytes()
        text = raw.decode('utf-8-sig')
        try:
            if kind == 'toml':
                updated = config(text)
            elif path.suffix == '.ts':
                updated = script(text, kind == 'registration')
            elif path.suffix == '.jsonl':
                updated = '\n'.join(record(line, root, kind) if line.strip() else line for line in text.split('\n'))
            else:
                updated = record(text, root, kind)
        except ValueError as error:
            raise ValueError(f'{path}: {error}') from error
        if updated != text or target != path:
            yield Change(path, target, updated.encode('utf-8-sig' if raw.startswith(b'\xef\xbb\xbf') else 'utf-8'))


def workflow_state(db, root):
    # Only deployment 4 belongs to this cutover. Retired deployments and native
    # conversations (entries, model output, tool transcripts) stay byte-for-byte.
    rows = db.execute('''SELECT r.document_id, r.seq, r.kind, r.version, r.content
        FROM document_revisions r JOIN documents d ON d.id=r.document_id
        WHERE d.kind IN (?, ?) ORDER BY r.document_id, r.seq''',
        ('durable-workflow.state', '"durable-workflow.state"'))
    active = set()
    for doc, seq, kind, version, text in rows:
        value = load(text)
        if kind == 'base':
            active.discard(doc)
            if (value.get('deployment') or {}).get('version') == 4:
                active.add(doc)
        if doc not in active:
            continue
        if version != 1:
            raise ValueError(f'unsupported workflow document version {version} at {doc}:{seq}')
        if kind == 'base':
            updated = convert(value, root, builtin=True)
        else:
            updated = []
            for operation in value:
                op, *args = operation
                if op == 'r':
                    updated.append([op, convert(args[0], root, builtin=True)])
                    continue
                if op not in ('s', 'd', 'a', 't', 'p', 'm'):
                    raise ValueError(f'unknown workflow delta at {doc}:{seq}')
                path, *payload = args
                if any(part in OPAQUE for part in path):
                    updated.append(operation)
                    continue
                new_path = [field(part) if i and path[i - 1] not in INDEXES else part for i, part in enumerate(path)]
                if op in ('s', 'p'):
                    name = path[-1] if path else ''
                    payload[-1] = convert(payload[-1], root, key=name, builtin=True)
                updated.append([op, new_path, *payload])
        if updated != value:
            db.execute('UPDATE document_revisions SET content=? WHERE document_id=? AND seq=?',
                       (dump(updated), doc, seq))
    if not active:
        return
    for row, kind, text in db.execute('SELECT id, kind, record FROM tasks'):
        kind = kind.strip('"')
        if kind not in ('durable-workflow.external-launch', 'durable-workflow.script-launch',
                        'durable-workflow.script-delivery', 'pi.tool'):
            continue
        value = load(text)
        if kind == 'pi.tool':
            if value.get('endedAt') is not None:
                continue
            checkpoint = value['state'].get('checkpoint') or {}
            if 'arguments' in checkpoint:
                raise ValueError(f'pending tool task {row}: finish or cancel it before upgrading')
            continue
        updated = convert(value, root, builtin=True)
        if updated != value:
            db.execute('UPDATE tasks SET record=? WHERE id=?', (dump(updated), row))


def upgrade(db, root):
    version, = db.execute('PRAGMA user_version').fetchone()
    if version not in (3, 4):
        raise ValueError(f'expected schema 3 or 4, got {version}; upgrade earlier versions first')
    if version == 3:
        # executescript would commit the transaction before the column rename.
        for statement in SQL.read_text('utf-8').split(';'):
            if statement.strip():
                db.execute(statement)
    db.execute('SELECT agent_id, dock_id FROM inner_agents LIMIT 0')
    for table in ('sessions', 'inner_agents'):
        for row, text in db.execute(f'SELECT rowid, launch_options FROM {table} WHERE launch_options IS NOT NULL'):
            try:
                options = load(text)
                if not isinstance(options, dict):
                    raise ValueError('expected object')
                updated = convert(options, root)
            except ValueError as error:
                raise ValueError(f'{table} row {row} launch_options: {error}') from error
            if updated != options:
                db.execute(f'UPDATE {table} SET launch_options=? WHERE rowid=?', (dump(updated), row))
    if db.execute('PRAGMA user_version').fetchone() != (4,) or db.execute('PRAGMA foreign_key_check').fetchone():
        raise ValueError('invalid version or foreign keys')
    return version


def copy_database(source, target):
    with closing(sqlite3.connect(source.as_uri() + '?mode=ro', uri=True)) as reader, \
            closing(sqlite3.connect(target)) as writer:
        reader.backup(writer)


def stage(root, source, folder, main):
    # Even a read-only WAL connection can write an SHM file. Preflight uses a private copy.
    copy = folder / source.relative_to(root)
    copy.parent.mkdir(parents=True, exist_ok=True)
    for suffix in ('', '-journal', '-wal', '-shm'):
        part = checked(root, Path(str(source) + suffix))
        if part.exists() and suffix != '-shm':
            shutil.copyfile(part, str(copy) + suffix)
    with closing(sqlite3.connect(copy.as_uri() + '?mode=rw', uri=True)) as db, db:
        db.execute('PRAGMA foreign_keys=ON')
        db.execute('BEGIN IMMEDIATE')
        if main:
            old_version = upgrade(db, root)
        else:
            workflow_state(db, root)
        if db.execute('PRAGMA integrity_check').fetchone() != ('ok',):
            raise ValueError(f'{source}: invalid database')
        if db.total_changes or main and old_version == 3:
            return copy
    return None


def replace(path, content):
    stream = tempfile.NamedTemporaryFile(dir=path.parent, delete=False)
    temporary = Path(stream.name)
    try:
        with stream:
            stream.write(content)
            stream.flush()
            os.fsync(stream.fileno())
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def apply_plan(root, data, changes, databases, materials):
    backup = Path(tempfile.mkdtemp(dir=data, prefix='pre-adr0033-'))
    print(f'Backup: {backup}', flush=True)
    for source in [c.source for c in changes] + list(databases):
        saved = backup / source.relative_to(root)
        saved.parent.mkdir(parents=True, exist_ok=True)
        if source in databases:
            copy_database(source, saved)
        else:
            shutil.copy2(source, saved)
    written = []
    restored = []
    moved = False
    try:
        for change in changes:
            if change.target != change.source:
                change.source.rename(change.target)
            written.append(change)
            replace(change.target, change.content)
        if materials.exists():
            materials.rename(root / '.manager-dock')
            moved = True
        # Publish the main database last. SQLite backup commits each staged image atomically.
        for source, staged in databases.items():
            copy_database(staged, source)
            restored.append(source)
    except BaseException:
        for source in reversed(restored):
            copy_database(backup / source.relative_to(root), source)
        if moved:
            (root / '.manager-dock').rename(materials)
        for change in reversed(written):
            if change.target != change.source:
                change.target.rename(change.source)
            shutil.copy2(backup / change.source.relative_to(root), change.source)
        raise


def migrate(root, apply):
    root = root.resolve(strict=True)
    data, files, materials = layout(root)
    changes = list(plan(root, files))
    for change in changes:
        print(change.source.relative_to(root), '->', change.target.relative_to(root))
    if materials.exists():
        print('.manager-zone -> .manager-dock')
    main = data / 'herdr-bot.db'
    if not main.is_file():
        raise ValueError(f'missing database: {main}')
    with tempfile.TemporaryDirectory() as temp:
        databases = {}
        for source in [*(data / 'pi-durable-native').glob('*/conversation.sqlite'), main]:
            try:
                staged = stage(root, source, Path(temp), source == main)
            except (ValueError, sqlite3.Error) as error:
                raise ValueError(f'{source}: {error}') from error
            if staged:
                databases[source] = staged
                print(source.relative_to(root))
        if not changes and not databases and not materials.exists():
            print('Already at version 4.')
            return
        if not apply:
            print(f'Dry run: {len(changes)} files, {len(databases)} databases. Use --apply with all writers stopped.')
            return
        apply_plan(root, data, changes, databases, materials)
    print('Upgraded to version 4.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--root', required=True, type=Path, help='installation directory, not .data')
    parser.add_argument('--apply', action='store_true', help='back up and apply changes (default: dry run)')
    args = parser.parse_args()
    try:
        migrate(args.root, args.apply)
    except (OSError, ValueError, sqlite3.Error) as exc:
        sys.exit(f'Migration failed: {exc}')
