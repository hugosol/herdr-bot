# Pi Suite resources and native MCP acceptance

Set `$TESTER` and `$BOT` and follow the isolation and evidence rules in the [testing guide](agents/testing.md).

`python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" accept-suite-pi-resources` covers public HTTP, startup, and native Pi launched by Herdr. A separate OMP Suite selects the same source resources as a comparison. That comparison does not replace the OMP matrix. Use installed agents and the native MCP manager, without SDK launch, source CLI, monkey-patching, or resource copies as a fallback.

## Prerequisites and commands

Use two explicit participating Git worktrees, installed Herdr/Pi/OMP on their
normal PATH launchers, Python 3.11+, Node.js, and the toolkit's required Bun
version. Prepare repository dependencies according to each repository's testing
instructions. Build this backend with a worktree-private Cargo target directory,
including its public path resolver. Build the current frontend, not a different
worktree's static assets:

```powershell
$TOOLKIT_WT = 'D:/worktrees/toolkit'
$ISOLATED_PATHS = 'D:/acceptance/pi-resource-paths.toml'
$EVIDENCE_DIR = 'D:/acceptance/pi-resource-run-unique'
$env:CARGO_TARGET_DIR = Join-Path $BOT 'backend/target'
Set-Location $BOT
bun install --cwd=frontend --frozen-lockfile
npm --prefix frontend run build
cargo build --manifest-path backend/Cargo.toml --bin pi-argonauts --bin pi-argonauts-paths
```

Supply a dedicated dependency-only TOML file, never the user's business/config
roots or authentication directory. These roots are read-only installed program
locations, not alternative implementations:

```toml
[core.roots]
herdr = 'C:/installed/herdr'
pi_package = 'D:/node_modules/@earendil-works/pi-coding-agent'
omp_package = 'D:/node_modules/@oh-my-pi/pi-coding-agent'
```

The runner resolves this file through the `pi-argonauts-paths.exe` built beside the
specified backend. It checks the backend's Cargo depfile names the supplied
source root and that the binary does not predate current Rust sources/manifest/
lockfile. It retains those source hashes, binary hash, tracked source hashes,
revision/diff, native launcher/package paths and host versions. This is local
build provenance, not a cryptographic reproducible-build attestation. Package
arguments must match what the installed PATH launchers actually load. There is
no fallback to another worktree, installed toolkit or user deployment.

```powershell
python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" accept-suite-pi-resources `
  --toolkit-worktree "$TOOLKIT_WT" `
  --backend "$env:CARGO_TARGET_DIR/debug/pi-argonauts.exe" `
  --paths-file "$ISOLATED_PATHS" --scenario all --evidence-dir "$EVIDENCE_DIR"
```

Use a separate `<id>/suite.json` for each host. Both declare `skills` as path
strings. Put each native server map in the corresponding package's `mcp.json`.
If the tester still requires a shared catalog or typed skill sources, mark the
comparison unverified. Keep both hosts' original-source checks.

`--evidence-dir` must not already exist. `--scenario` selects one named scenario
for narrower feedback; only `all` attempts the complete owned matrix. No scenario
is silently skipped, and failures do not prevent independent scenarios from
being attempted. Selected skills and extensions load directly from their source
paths without creating symlinks. Missing dependencies, startup failure,
mismatched results and cleanup failure return
nonzero. The runner does not install programs, elevate privileges, modify PATH,
read real authentication, enable LAN/mDNS, run real shutdown or operate existing
user Agent/daemon processes.

## Independent observations

| Scenario | Coverage and independent oracle |
| --- | --- |
| `selected` | P6/P7/P9/P10: two independent single-harness Suites select shared source resources. Pi runs in two distinct working directories. Central root and declaration-relative source paths contain spaces. Exactly `selected-relative` and `selected-root` are advertised despite user, project, wrong-directory, unselected, and new-source sentinels. Native reads consume the original skill body, script, and asset literals. Verify the direct source paths and unchanged bytes, with no generated skill or extension links. Both Suites name the concrete `relative package/extension/probe.ts` entry. The native extension factory imports sibling TypeScript and a local dependency and reads its `import.meta.url` asset from the original package. The independent result is `PACKAGE-ASSET-482:64` (19×3+7). No generated extension manifest substitutes for native loading. The same Pi launch calls both the built-in and Suite MCP endpoints. |
| `append` | P17/P19: an initially empty project calls native `NATIVE-FILE-113` and package-defined `SUITE-FILE-997`; no project MCP file is written. |
| `same-name` | P20: a native file entry beats the same-named registered Suite entry; the losing endpoint has zero initializes/calls. |
| `equivalent` | P20: equivalent URLs under different names retain both Pi servers; each native tool name is called, producing two connections and two reads of the same independent file. Pi's public MCP guide states that the same URL under different names retains separate sign-ins; OMP's URL-based deduplication is not imposed on Pi. |
| `disabled` | P20: a disabled file entry beats an enabled Suite entry; zero connections/calls to that endpoint, plus native disabled status. |
| `empty` | P21: explicit empty Suite MCP list still calls the native file server. |
| `unreadable-skill`, `unreadable-extension` | P46: lock the selected skill file or extension after preview. Confirm launch still passes the path to Herdr. Capture actual native discovery, load errors and requests separately. A directory check does not inspect the skill file inside it. |
| `generation-failure` | P46: after preview a normal file blocks the owned output directory; launch refuses instead of continuing empty. |
| `incompatible` | P46: after preview, the owned persisted Pi Task is explicitly changed to reference an existing OMP Suite; Pi startup rejects before Herdr/model invocation. Suite harness remains immutable. |
| `unreachable` | P46: a syntactically valid native MCP endpoint is unreachable. Normal startup and the working native MCP call still happen; real tool failure and native `/mcp` error/state are retained, not a new all-ready gate. |

MCP endpoints are test-owned HTTP protocol servers that read independent files;
they replace only the external remote service. Pi's builtin MCP, connection
handling, override/equivalence/disable rules, tools and `/mcp` UI remain real.
Initialize/call counts are observed at those endpoints, not at an internal wrapper.
The controlled loopback model chooses predetermined tool calls; this verifies
resource/protocol mechanisms, not model autonomy or model output quality.

Every scenario retains actual HTTP/model requests and tool results, native
terminal/status/history, final artifacts, wire responses, and owned process exit
confirmation. Both stdout/stderr are continuously drained. Primary errors and
cleanup failures are separate. The summary marks a coverage item verified only
when the entire scenario and cleanup succeeded. Nonempty logs, a valid generated
manifest, an unrelated green suite, or a successful CLI configuration test are
not S4 consumption evidence.

For a malformed package, check that other packages remain selectable and the
editor can read the broken JSON. Use the [package and Task checks](agents/testing.md#suite-配置与-task-api-格式)
for repair, reference protection and conflict handling.

## Regression and complete delivery checks

The runner's S3 fail-closed regression does not launch agents:

```powershell
$env:PI_ARGONAUTS_WORKTREE = $BOT
$env:SUITE_ACCEPTANCE_TOOLKIT = $TOOLKIT_WT
python "$TESTER/scripts/accept-suite-pi-resources.test.py"
```

From the Pi-Argonauts worktree, record each result separately:

```powershell
Set-Location $BOT
node scripts/test-backend.mjs
npm --prefix frontend test
npm --prefix frontend run test:browser:build
```

From the toolkit worktree, use the prescribed Bun and frozen dependencies. Set
all interop inputs explicitly; `PI_ARGONAUTS_BINARY`/`PI_ARGONAUTS_METADATA` do not set
the separate workflow fixture's source root:

```powershell
Set-Location $TOOLKIT_WT
$env:PI_ARGONAUTS_REPO = $BOT
$env:PI_ARGONAUTS_BINARY = Join-Path $env:CARGO_TARGET_DIR 'debug/examples/safe_shutdown_shell.exe'
$env:PI_ARGONAUTS_METADATA = Join-Path $BOT 'meta-data/task-options.toml'
# If temporary worktrees do not share the recorded sibling baseline checkouts:
$ORIGINAL_TOOLKIT_ROOT = 'D:/sources/original-toolkit-checkout'
$env:OMP_BASELINE_RECORD_ROOT = $ORIGINAL_TOOLKIT_ROOT
bun install --frozen-lockfile
bun run typecheck
bun run check:integrations
bun run test
```

These global checks supplement the scenario matrix; they do not replace it.
The public `--pi-suite-config` factory channel and installed Pi CLI regression
live in toolkit's `extensions/pi-suite/README.md` and `tests/pi-suite/`.
