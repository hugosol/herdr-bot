"""Upgrade a stopped herdr-bot installation from ADR 0032's v2 format. Python 3.11+."""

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


SQL = Path(__file__).resolve().parents[1] / 'backend/database/002_to_003_agents.sql'
HARNESSES = ('pi', 'omp', 'pi-durable')
FIELDS = {
    'chatId': 'agentId', 'chat_id': 'agent_id', 'chatNo': 'agentNo', 'chat_no': 'agent_no',
    'chiefChatId': 'chiefAgentId', 'parentChatId': 'parentAgentId', 'rootChatId': 'rootAgentId',
    'agentType': 'harness', 'agent_type': 'harness', 'agentPath': 'harnessPath',
    'agentStartOutcome': 'harnessStartOutcome', 'agent_start_outcome': 'harness_start_outcome',
    'chat': 'agent', 'chats': 'agents',
}
# Their children are keyed by business IDs, not schema field names.
INDEXES = {'nodes', 'chats', 'agents', 'previews', 'native-launches'}
# Neither parameters nor native payloads are herdr-bot records.
OPAQUE = {'parameters', 'properties', 'schema', 'zoneBindings', 'nodeTitles', 'inputRule',
          'outputRule', 'map', 'bot', 'body', 'workflow', 'messages', 'tools', 'phases',
          'arguments', 'launchArgs', 'lifecycle', 'cardStyle'}


def object_from_pairs(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError('duplicate JSON key')
    return result


def references(value):
    return re.sub(r'\$\{core\.chat(\.agents)?(?=[.}\[])',
                  lambda m: '${core.agent' + ('.harnesses' if m[1] else ''), value)


def extension(value):
    if re.fullmatch(r'(?:(?:pi|omp)-)?(?:node|chief|manager)-chat', value):
        return value.removesuffix('chat') + 'agent'
    return re.sub(r'(^|[/\\])(node|chief|manager)-chat(?=\.ts$)', r'\1\2-agent', value)


def convert(value, field, *, delegation=False, claim=False):
    if isinstance(value, list):
        return [convert(v, field, delegation=delegation, claim=claim) for v in value]
    if isinstance(value, str):
        if field in ('type', 'kind', 'domain', 'stage', 'code', 'error') and re.fullmatch(r'[\w-]+', value):
            return value.replace('AgentStartRejected', 'HarnessStartRejected').replace(
                'chat_creation', 'agent_launch').replace('Chat', 'Agent').replace('chat', 'agent')
        if field in ('skills', 'extensions', 'prompts', 'entrypoint'):
            return extension(references(value))
        return value
    if not isinstance(value, dict):
        return value
    result = {}
    for key, child in value.items():
        if field in INDEXES:
            result[key] = convert(child, 'record', delegation=delegation, claim=claim)
            continue
        if key == 'chatNameRule' and field in ('launch-options', 'launchOptions', 'launch_options', 'task_launch'):
            continue
        if delegation and field == 'task' and key == 'chatName':
            # Retired snapshot metadata previously discarded by the journal reader.
            continue
        name = FIELDS.get(key, key)
        if key == 'agent' and child in HARNESSES:
            name = 'harness'
        elif delegation and key == 'creation':
            name = 'launch'
        elif delegation and field == 'creation' and key == 'id':
            name = 'launchId'
        elif (claim or delegation) and key == 'creationId':
            name = 'launchId'
        if name in result:
            raise ValueError(f'conflicting fields for {name}')
        result[name] = child if key in OPAQUE else convert(child, key, delegation=delegation, claim=claim)
    return result


def json_record(text, kind):
    original = json.loads(text, object_pairs_hook=object_from_pairs)
    if not isinstance(original, (dict, list)):
        raise ValueError('expected a JSON document or record')
    if kind == 'launch-options' and not isinstance(original, dict):
        raise ValueError('expected launch options object')
    if kind == 'suite-config':
        # External MCP, LSP and DAP keys are not part of the domain contract.
        def paths(value):
            if isinstance(value, str):
                return references(value)
            if isinstance(value, list):
                return [paths(item) for item in value]
            if isinstance(value, dict):
                return {k: paths(v) for k, v in value.items()}
            return value
        updated = paths(original)
    else:
        updated = convert(original, kind, delegation=kind == 'delegations', claim=kind == 'chief')
    if kind == 'launch-options' and updated.get('harness') not in HARNESSES:
        raise ValueError('invalid launch harness')
    if updated == original:
        return text
    return json.dumps(updated, ensure_ascii=False, allow_nan=False, indent=2 if '\n' in text else None)


# Keep TOML comments, spacing, literal paths and multiline strings. Parse both
# sides so invalid or colliding assignments abort before replacing any file.
TOKEN = re.compile(r'''\#[^\n]*|"""(?:\\.|(?!""").)*"""|''' + r"'''.*?'''" +
                   r'''|"(?:\\.|[^"\\])*"|'[^']*'|[\w-]+|[.\[\]{}=,\n]''', re.S)


def toml_document(text, catalog):
    tomllib.loads(text)
    section, key, containers = [], [], []
    header = value = False

    def token(match):
        nonlocal header, value, section, key
        raw = match[0]
        if raw == '\n':
            if not containers:
                header = value = False
                key = []
        elif raw == '[' and not value:
            header = True
        elif raw == ']' and header:
            section = key
        elif raw in ('[', '{'):
            containers.append((raw, section, key))
            if raw == '{':
                section, key, value = section + key, [], False
        elif raw in (']', '}'):
            _, section, key = containers.pop()
            value = True
        elif raw == ',':
            if containers[-1][0] == '{':
                key, value = [], False
        elif raw == '=':
            value = True
        elif raw[0] in '#.':
            pass
        elif value:
            raw = references(raw)
            if catalog and section == ['extensions'] and key in (['id'], ['label'], ['entrypoint']):
                if raw[0] in "'\"":
                    raw = raw[0] + extension(raw[1:-1]) + raw[-1]
        else:
            word = raw.strip("'\"")
            prefix = ([] if header else section) + key
            key.append(word)
            if word == 'chat' and prefix[-1:] == ['core']:
                return 'agent'
            if word == 'agents' and (prefix[-2:] == ['core', 'chat'] or (catalog and not prefix)):
                return 'harnesses'
            if catalog and word == 'agent' and prefix == ['extensions']:
                return 'harness'
        return raw

    updated = TOKEN.sub(token, text)
    tomllib.loads(updated)
    return updated


def checked(root, path):
    path = Path(os.path.abspath(path))
    if not path.is_relative_to(root):
        raise ValueError(f'path outside --root: {path}')
    current = root
    for part in path.relative_to(root).parts:
        current /= part
        try:
            meta = current.lstat()
        except FileNotFoundError:
            break
        if stat.S_ISLNK(meta.st_mode) or getattr(meta, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f'links are not supported: {current}')
    return path


def layout(root):
    shared = root / 'herdr-bot.toml'

    def config(path):
        return tomllib.loads(checked(root, path).read_text('utf-8-sig')) if path.exists() else {}

    base = config(shared)
    local = checked(root, root / base.get('local_file', 'config.toml'))
    override = config(local)
    roots = {}

    def location(group, name, default):
        for source, directory in ((override, local.parent), (base, root)):
            table = source
            for part in group.split('.'):
                table = table.get(part, {})
            if name in table:
                raw = table[name]
                break
        else:
            raw = default
            directory = root
        for token, path in roots.items():
            raw = raw.replace('${core.roots.' + token + '}', str(path))
        if '${' in raw:
            raise ValueError(f'unresolved path: {group}.{name}')
        return checked(root, directory / raw)

    for name, default in [('project', '.'), ('meta_data', '${core.roots.project}/meta-data'),
                          ('data', '${core.roots.project}/.data')]:
        roots[name] = location('core.roots', name, default)
    files = {shared: 'toml', local: 'toml', root / 'setup.toml': 'toml',
             location('tasks', 'storage_file', '${core.roots.meta_data}/tasks.json'): 'tasks',
             location('tasks', 'metadata_file', '${core.roots.meta_data}/task-options.toml'): 'catalog',
             root / 'meta-data/triggers.json': 'triggers', roots['meta_data'] / 'triggers.json': 'triggers'}
    suites = location('suites', 'directory', '${core.roots.meta_data}/suites')
    if suites.exists():
        for package in suites.iterdir():
            if checked(root, package).is_dir():
                for name in ('suite.json', 'tasks.json', 'setup.toml', 'mcp.json', 'lsp.json', 'dap.json'):
                    files[package / name] = {'suite.json': 'suite', 'tasks.json': 'tasks',
                                             'setup.toml': 'toml'}.get(name, 'suite-config')
    data = roots['data']
    for name in ('chief.json', 'delegations.json', 'delegations.previews.json', 'topology.json',
                 'chief-reports.jsonl', 'chief-reports.notifications.jsonl', 'chief-reports.receipts.jsonl'):
        files[data / ('session-history.' + name)] = name.split('.')[0]
    native = checked(root, data / 'pi-durable-native')
    files[native / 'native-launches.json'] = 'native-launches'
    files[native / 'chat-topology.json'] = 'topology'
    files[native / 'agent-topology.json'] = 'topology'
    for directory, names in [(native, ('map-launch.json',)), (data / 'workflow-runs',
            ('run.json', 'history.jsonl', 'messages.jsonl', 'durable-launch.json'))]:
        if checked(root, directory).exists():
            for item in directory.iterdir():
                if checked(root, item).is_dir():
                    for name in names:
                        files[item / name] = 'run'
    receipts = checked(root, data / 'workflow-runs.launches')
    for path in receipts.glob('*.json'):
        files[path] = 'receipt'
    return data, files


@dataclass
class Change:
    source: Path
    target: Path
    content: bytes


def plan(root, files):
    for path, kind in files.items():
        if not checked(root, path).exists():
            continue
        target = path
        if path.name == 'chat-topology.json':
            target = path.with_name('agent-topology.json')
            if target.exists():
                raise ValueError(f'both topology files exist in {path.parent}')
        raw = path.read_bytes()
        text = raw.decode('utf-8-sig')
        try:
            if kind in ('toml', 'catalog'):
                updated = toml_document(text, kind == 'catalog')
            elif path.suffix == '.jsonl':
                lines = text.split('\n')
                updated = '\n'.join(json_record(line, kind) if line.strip() else line for line in lines)
            else:
                updated = json_record(text, kind)
        except ValueError as error:
            raise ValueError(f'{path}: {error}') from error
        if updated != text or path != target:
            yield Change(path, target, updated.encode('utf-8'))


def upgrade_database(db):
    # executescript commits pending transactions in Python 3.11.
    for statement in SQL.read_text('utf-8').split(';'):
        if statement.strip():
            db.execute(statement)
    for table in ('sessions', 'inner_agents'):
        for row_id, text in db.execute(f'SELECT rowid, launch_options FROM {table} WHERE launch_options IS NOT NULL'):
            try:
                updated = json_record(text, 'launch-options')
            except ValueError as error:
                raise ValueError(f'{table} row {row_id} launch_options: {error}') from error
            if updated != text:
                db.execute(f'UPDATE {table} SET launch_options = ? WHERE rowid = ?', (updated, row_id))


def check_database(db):
    db.execute('SELECT agent_id, root_harness FROM agents LIMIT 0')
    db.execute('SELECT agent_id, harness, launch_options FROM sessions LIMIT 0')
    db.execute('SELECT agent_id, launch_options FROM inner_agents LIMIT 0')
    if db.execute('PRAGMA user_version').fetchone() != (3,):
        raise ValueError('incorrect database version after migration')
    if db.execute('PRAGMA foreign_key_check').fetchone() or db.execute('PRAGMA integrity_check').fetchone() != ('ok',):
        raise ValueError('database integrity check failed')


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


def migrate(root, apply):
    root = root.resolve(strict=True)
    data, files = layout(root)
    source = checked(root, data / 'herdr-bot.db')
    if not source.is_file():
        raise ValueError(f'missing database: {source}')
    changes = list(plan(root, files))
    for change in changes:
        print(change.target.relative_to(root))
    with tempfile.TemporaryDirectory() as temp:
        # A read-only SQLite connection can still create -shm. Preview on a
        # private copy, including any uncheckpointed pages from the stopped app.
        path = source if apply else Path(temp) / source.name
        for suffix in ('', '-wal', '-journal', '-shm'):
            original = checked(root, Path(str(source) + suffix))
            if not apply and suffix != '-shm' and original.exists():
                shutil.copyfile(original, str(path) + suffix)
        with closing(sqlite3.connect(path.as_uri() + '?mode=rw', uri=True, timeout=0)) as db, db:
            db.execute('PRAGMA foreign_keys = ON')
            db.execute('BEGIN IMMEDIATE')
            version = db.execute('PRAGMA user_version').fetchone()[0]
            if version not in (2, 3):
                raise ValueError(f'unsupported database version {version}; expected 2 or 3')
            if version == 3 and not changes:
                check_database(db)
                print('Already at version 3.')
                return
            if apply:
                backup = Path(tempfile.mkdtemp(dir=data, prefix='pre-adr0032-'))
                print(f'Backup: {backup}', flush=True)
                with closing(sqlite3.connect(source.as_uri() + '?mode=ro', uri=True)) as reader, \
                        closing(sqlite3.connect(backup / source.name)) as saved:
                    reader.backup(saved)
                for change in changes:
                    saved_path = backup / change.source.relative_to(root)
                    saved_path.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(change.source, saved_path)
            if version == 2:
                upgrade_database(db)
            check_database(db)
            if not apply:
                print(f'Dry run: database {version} -> 3, {len(changes)} files. Use --apply with the service stopped.')
                return
            written = []
            try:
                for change in changes:
                    if change.source != change.target:
                        change.source.rename(change.target)
                    try:
                        replace(change.target, change.content)
                    except BaseException:
                        if change.source != change.target:
                            change.target.rename(change.source)
                        raise
                    written.append(change)
                db.commit()
            except BaseException:
                db.rollback()
                for change in reversed(written):
                    replace(change.target, (backup / change.source.relative_to(root)).read_bytes())
                    if change.source != change.target:
                        change.target.rename(change.source)
                raise
    print(f'Upgraded to version 3, {len(changes)} files changed.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--root', required=True, type=Path, help='installation directory, not .data')
    parser.add_argument('--apply', action='store_true', help='back up and apply changes (default: dry run)')
    args = parser.parse_args()
    try:
        migrate(args.root, args.apply)
    except (OSError, ValueError, sqlite3.Error) as exc:
        sys.exit(f'Migration failed: {exc}')
