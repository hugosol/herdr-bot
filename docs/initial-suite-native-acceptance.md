# Initial Suite native acceptance

Set `$TESTER` and `$BOT` and follow the isolation and evidence rules in the [testing guide](agents/testing.md).

`python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" accept-initial-suites` owns P11's exploration OMP directory-set,
exploration Pi explicit-skill and implementation OMP directory-set scenarios, P42's actual
`hyper-auto-coding` command, and P44's complete two-repository delivery manifest
and public-entrypoint consistency. The approved interfaces are isolated
startup/deployment (S3), existing Task/Suite/Agent HTTP (S2), and installed native
hosts launched by real Herdr (S4). No product test-only endpoint is added.

## Dependencies and preparation

Build from `$BOT`. Pass a separate toolkit Git worktree containing the delivered
Pi Suite extension. The wrapper binds `$BOT` before the scenario, regardless of
the shell's current directory. Use Python 3.11+ and the installed Herdr, OMP, and
Pi. Do not install or patch the hosts, change PATH, elevate privileges, launch a
source CLI or SDK-built agent, or replace the native tool manager.

Build this worktree's frontend and backend according to the repository testing
instructions. The runner checks the Cargo depfile, source timestamps, frontend
freshness, binary hash, normal PATH launchers and their installed package roots.
Do not substitute another worktree's binary or static assets.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $BOT 'backend/target'
Set-Location $BOT
bun install --cwd=frontend --frozen-lockfile
npm --prefix frontend run build
cargo build --manifest-path backend/Cargo.toml --bin pi-argonauts --bin pi-argonauts-paths
$env:PI_ARGONAUTS_WORKTREE = $BOT
python "$TESTER/scripts/accept-initial-suites.test.py"
```

Supply a **dependency-only** paths file. Each root is an existing read-only
program, source skill collection or individual installed Herdr integration;
never point it at a user auth/config directory. Resolve roots using the delivered
`pi-argonauts-paths` binary, not a second TOML/root-reference implementation.

```toml
[core.roots]
herdr = 'C:/installed/herdr'
pi_package = 'D:/node_modules/@earendil-works/pi-coding-agent'
omp_package = 'D:/node_modules/@oh-my-pi/pi-coding-agent'
pi_state_extension = 'D:/readonly-integrations/herdr-agent-state.ts'
omp_state_extension = 'D:/readonly-integrations/herdr-omp-agent-state.ts'

[features.suite.skills]
wayfinder = 'D:/sources/oh-my-wayfinder'
wayfinder_skills = '${features.suite.skills.wayfinder}/skills'
expert_translate = 'D:/sources/expert-tranlate'
pdf_book_translate = 'D:/sources/pdf-book-translate'

[features.suite.extensions]
pi_extensions = 'D:/sources/pi-extension'

[features.suite.dap]
codelldb = 'D:/tools/codelldb'
```

The current exploration Pi declaration names the `pi-web-access/index.ts` source
entry directly in the Pi Suite's `extensions` array. Prepare that source and its runtime dependencies
before running acceptance. Pi entries must name a concrete file, not a package
directory. Suite paths preserve root references, including the owned toolkit
replacement; there is no optional metadata catalog.
The independent `web-access-pi` Suite is not a scenario in this historical initial-Suite
matrix. Its existence and the shared extension declaration do not make this runner
proof of web tool registration or search-provider availability.

Choose explicit Git baselines immediately before this feature's delivery changes
in each participating repository. The manifest records every delivered changed
file (including uncommitted/untracked source), deleted files, current hashes,
contributing commits and production diff, excluding disposable `.scratch` data.
Do not choose HEAD merely to conceal earlier contributions. Both baselines must
be ancestors of their respective current source revisions. This evidence is not
a new workflow scheduling gate or a claim that unrelated checks passed.

Set `$PI_ARGONAUTS_BEFORE_SUITES` and `$TOOLKIT_BEFORE_SUITES` to those revisions.
Replace the example paths with the paths for this run.

```powershell
$TOOLKIT_WT = 'D:/worktrees/toolkit'
$ISOLATED_DEPENDENCIES = 'D:/acceptance/initial-suite-paths.toml'
$NEW_EXCLUSIVE_EVIDENCE_DIR = 'D:/acceptance/initial-suite-run-unique'
python "$TESTER/run.py" --pi-argonauts-worktree "$BOT" accept-initial-suites `
  --toolkit-worktree "$TOOLKIT_WT" `
  --pi-argonauts-base "$PI_ARGONAUTS_BEFORE_SUITES" --toolkit-base "$TOOLKIT_BEFORE_SUITES" `
  --backend "$env:CARGO_TARGET_DIR/debug/pi-argonauts.exe" `
  --paths-file "$ISOLATED_DEPENDENCIES" --scenario all `
  --evidence-dir "$NEW_EXCLUSIVE_EVIDENCE_DIR"
```

## Independent native observations

Use an independent list of expected names and source paths. Copy the delivered
`meta-data/suites/<id>/` packages into an isolated deployment. Bind local keys
to the approved sources and the owned Toolkit copy. Do not derive expected
skills from the packages under test. If the external runner still copies a
single catalog, record the matrix as unverified.

For the two OMP scenarios, check the Wayfinder skills directory and the
corresponding `dependent-skills/codebase-exploration` or
`dependent-skills/code-implementation` directory. Both exploration Suites
also select the translation sources through `expert_translate` and
`pdf_book_translate`. Pi names individual paths. Compare each host's actual
names and files under its [native discovery rules](adr/0024-portable-suite-packages.md).
The product passes extension and skill paths directly. It does not copy the
sources, create links or expand package manifests.

Exclude live access records from the owned Toolkit copy. Redirect connect-argo
and workflow traffic to the loopback backend. Point the package's MCP command
at a controlled external server and use the real native MCP manager. This does
not test the real
codebase-memory service.

A test-owned fixed extension registers an observation command using the native
public extension API. Its `pi.getCommands()` snapshot is the host's actual loaded
skill/extension command set and source metadata. This includes manual-only
`expert-translate`, which a model-prompt-only check could miss. Exact equality
rejects missing, duplicate, renamed and extra skills. Each discovered source is
independently resolved against the approved Wayfinder, dependency or translation
source and hashed. Use the configured `expert_translate` root, not a guess
based on the upstream checkout name. `to-tickets` is required;
`to-ticket` is not accepted. Config existence or the copied definition alone
never certifies P11.

Implementation OMP must first expose exactly one **actually registered**
extension command named `hyper-auto-coding`. The runner then sends
`/hyper-auto-coding` with no slug through Herdr's native pane input and requires
the real handler's `用法: /hyper-auto-coding <slug>` response. This branch precedes
spec reads, workflow/Phase 2, worktree creation, TDD and retro. An initial prompt
string or registration list alone is not P42 evidence. No user task is executed:
any model request or task `.scratch` output fails acceptance.

P44 separately retains both complete delivery inventories, build/source identity,
installed Herdr/OMP/Pi package hashes before and after, ordinary launcher/package
identity and the OS-observed installed CLI process under owned Herdr. Product
diffs reject runtime monkey-patching and SDK reconstruction patterns. Use the
existing global OMP installation with `--no-skills` and explicit `--skill`
paths. Do not modify host source, replace the global installation or deploy a
new host build. Check the actual OS process ExecutablePath and CommandLine against
the existing launcher/package identity, not just a declared package path or hash.
These consistency checks do not make a missing native entrypoint pass: all three
real scenarios and cleanup are required for P44.

## Isolation, results and limits

Every scenario owns fresh HOME/USERPROFILE/APPDATA/LOCALAPPDATA/XDG/native state,
configuration, generated resources, dynamic loopback ports, a named Herdr server
and processes. Individual installed state-extension files are loaded read-only;
no adjacent credentials/settings/history are read. Process stdout/stderr are
continuously consumed. Normal and failed launches stop owned services and await
their exits, with native/terminal descendants observed through Windows process
handles. Original failures and cleanup failures remain separate in evidence.

The evidence directory must not already exist. Store raw runs under this
feature's disposable evidence area and exclude only that run directory locally;
do not commit native histories, credentials or raw logs. `evidence.json` reports
all five coverage entries as unverified until their complete owning observation
and cleanup succeeds. `--scenario exploration-omp|exploration-pi|implementation-omp`
is narrower feedback and cannot yield full acceptance. `--timeout` bounds each
observation (default 90s, maximum 300s), not a retry budget. Scenarios are attempted
independently; one failure does not prevent the remaining scenarios.

Missing skill sources, Pi public factory flag/version incompatibility, an OMP
final available skill list or source that differs from the selected collections,
host dependency failures, a missing native response or cleanup failure are nonzero
and explicitly unverified. Native default-directory scanning alone is not a
failure of the final-list isolation contract. Never
substitute junctions, copied skills, source-CLI success, historical prototypes,
configuration counts or unrelated green tests. The S3 CLI regression proves
foreign-backend evidence fails closed; it is not an S4 success claim. Complete
backend/frontend regressions supplement, but cannot replace, this native matrix.
