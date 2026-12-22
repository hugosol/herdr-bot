# herdr-bot

[中文文档](./README.cn.md)

herdr-bot helps you organize and reuse your agent workflows. It's a **harness of harnesses** for [Pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) and [oh-my-pi (OMP)](https://www.npmjs.com/package/@oh-my-pi/pi-coding-agent) on Windows.

When you find a good way to work with an agent, save it as a **Task**. The next time you need it, pick a repository and start a fresh session. You can also borrow someone else's approach by installing their skills and extensions. Choose which sessions load them instead of adding every tool to your global setup.

[Install on Windows x64 (中文)](./docs/GETTING-STARTED.md) · [Build from source](#build-on-windows) · [Browse the Tasks](./meta-data/tasks.json) · [Browse the Suites](./meta-data/suites/)

## What can you do with it?

### Bring pstack into one OMP session

Select the [pstack Suite](./meta-data/suites/pstack-grilling-suite-omp/) for an OMP Task. Once you've [set up the tools](#use-a-suite), that one choice loads pstack's skills, its OMP extensions and the `codebase-memory-mcp` server. Use `/poteto-mode` to toggle pstack's engineering rules in the session. Your other Tasks can keep their own toolsets.

Two [Tasks in this repository](./meta-data/tasks.json) use the same [pstack-grilling-suite](./meta-data/suites/pstack-grilling-suite-omp/suite.json) but start very different conversations:

- **pstack** starts with `grill-with-docs` to work through open questions and record decisions.
- **对话式架构重构** (interactive architecture refactoring) starts with `improve-codebase-architecture`. Its saved instructions ask the agent to discuss options in the conversation instead of generating an HTML report.

The Suite determines which tools are available. The Task captures how you like to use them.

### Keep several sessions open

Start a Pi or OMP session in Herdr App or Herdr TUI. Use **agent** to see which sessions are working, find one in its terminal, or resume a past conversation. In **dock**, browse the files and review the Git diff alongside the agent's work.

### Run a routine on demand or on a schedule

Combine TypeScript scripts and agent sessions into a workflow you can launch in one go. The [GitHub repository exploration Map](./meta-data/workflow-maps/github-repository-exploration.json) uses scripts to make a shallow clone over SSH and register the directory. It then opens an OMP session in that repository so you can ask questions.

Use [Trigger](./meta-data/docs/usage.md#trigger-页面) to call a Bot or send a message at startup, at a specific time, or on a cron schedule. The included [startup rule](./meta-data/triggers.json) asks Pi to compare this month's GitHub Trending list with your local repositories. It lists what's missing without cloning anything. The example rules are off by default.

## Why a web interface?

Your repositories, tools and sessions stay on your Windows machine. On the same LAN, open herdr-bot on your phone to launch a Task, check a diff or review a workflow approval. For the terminal itself, use the Herdr App client or connect over SSH and open Herdr TUI.

Once you've allowed LAN access, open `http://herdr-bot.local:18787/` or use the host's LAN IP. Away from home, connect both devices through [Tailscale](https://tailscale.com/) and use the host's Tailscale IP on the same port. No public port forwarding is needed.

> **Only allow trusted devices to connect.** The web interface has no login. Anyone who can reach it can run agents and scripts, change Git repositories and shut down the host. Start on loopback. For remote access, restrict the listening interface and firewall rules to your trusted network.

## Core primitives

**Everything is a Task.** Start by describing how you want a session to begin. You can reuse that setup in another repository, give it a different toolset, or make it a step in a larger workflow.

| Primitive | What you control |
| --- | --- |
| Task | Choose a harness, model, instructions, initial skill and optional Suite. You can launch multiple Agents with one Task. |
| Agent | A conversation with a persistent identity. Through `connect-bot`, one Agent can group multiple native sessions. Choose a specific session to resume. |
| Harness | The software that runs an Agent. Choose Pi, OMP or pi-durable to match the Task. |
| Suite | Which skills, MCP servers and extensions to load for Pi or OMP. Each Suite targets one of the two. |
| Dock | Where to work. Register a local directory, manage its Git repository and use it as the session's working directory. |
| Bot | A reusable capability backed by a Task, a TypeScript script or a workflow. Call it on its own or use it as a step. |
| Scheduler | How Bots work together. Define a workflow as a **Map** of steps, dependencies and handoffs. A Map can call another Map. |
| Console | Where you talk to Agents and follow workflows. Ask the **chief** to clarify a request, propose a Bot and delegate the work with your approval. |

## Durable orchestration

You don't have to leave a workflow running until it finishes. **pi-durable** saves the chain of calls, including nested Maps. You can shut down the service, start it again later and choose **Resume** in the Console history. Open a child Map to see where it left off, then return to its parent.

For example, [Create Task](./meta-data/workflow-maps/create-task-v2.json) calls [Create Bot](./meta-data/workflow-maps/create-bot-v2.json) to make the new Task available to other workflows. When you resume, calls that already started keep the definitions they started with.

## Bootstrapping

A system bootstraps when you can use its own rules and tools to extend what it can do. In herdr-bot, creating a workflow can itself be a workflow.

- In `meta-task`, **Task 创建者** asks about the job, expected inputs, result and permissions, then saves a reusable Task.
- In `meta-map`, [创建map](./meta-data/workflow-maps/plan_workflow.json) turns a request into a Map and refines the instructions for its steps. You can review the saved workflow before running it.

You can work on herdr-bot itself, too. Register its checkout as a Dock and run **taste-skill页面重构**. This developer Task uses the [taste-skill Suite](./meta-data/suites/taste-skill-omp/) to inspect and redesign a page for desktop and mobile. Like any code change, you can review the diff before you keep it.

## Share your workflows

To share a Suite, copy its directory, such as [`pstack-grilling-suite-omp/`](./meta-data/suites/pstack-grilling-suite-omp/), into `meta-data/suites/` on the other machine. Keep the directory name so existing Tasks can find it. The recipient supplies the tools and sets their local paths.

For a whole workflow, put the [Map and its supporting files](./meta-data/workflow-maps/), referenced [Bots](./meta-data/bots/), [scripts](./meta-data/scripts/) and Suites in a Git repository or archive. Include entries from the [root Task file](./meta-data/tasks.json) only if they are not already in a Suite’s `tasks.json`. Keep each Task ID in exactly one file. List the Dock IDs and dependencies they'll need to configure.

Review commands, prompts and credentials before sharing. Keep `config.toml`, `config.local.toml`, `.data/` and authentication files private. See [how to copy a Suite](./docs/usage.md#复制一个-suite-到另一台机器).

## Getting started

### Install the Windows x64 release

[Console with pi-durable](./docs/usage.md#console-平台支持与工具权限) runs on Windows only. Linux is not supported or tested.

Extract `herdr-bot-<version>-windows-x64.zip` into an empty folder. Double-click `herdr-bot.exe` to generate `config.toml`. Open **Config** and follow [setup.md](./setup.md) for the capabilities you use. An explicit `--config` takes priority. Otherwise, the service looks for `herdr-bot.toml` beside the EXE first and in the working directory only if that file is absent. The release defaults to Direct and listens on `127.0.0.1:18787`. Follow the [installation guide in Chinese](./docs/GETTING-STARTED.md), also included as `GETTING-STARTED.md` beside the EXE.

Install Node.js separately. We recommend an LTS release. Below `toolchain.node.minimum_version`, herdr-bot warns and tries to run. Missing capabilities such as native TypeScript support can still prevent startup. The release includes pi-durable and its npm dependencies. For terminal sessions, install Pi or OMP and set up pi-pidgin with Bun. OMP and script Bots also need Bun at runtime. Direct doesn't need Herdr. App needs `herdr-app` and `hc`, TUI needs `herdr`, and Git operations need Git.

To upgrade, stop all writers and back up the installation. Follow the [upgrade guide](./docs/GETTING-STARTED.md#升级并保留数据) before applying `herdr-bot-<version>-windows-x64-update.zip`. Neither ZIP ships a local configuration. Only the installer includes `meta-data/`. The update replaces product files and built-in hosts, not your definitions or `.data/`. For a version 1 database, first use the archived `migrate-orchestrate-history` from source commit `75dc3d07` on an offline copy and verify the imported history. Run `migrate-chat-names` offline to remove naming rules from retained Task and Trigger definitions. Use `migrate-config` for local overrides and Suite declarations you keep. Then use Python 3.11 or later to preview `python scripts/migrate-agents.py --root PATH` on the installation directory. Review the changes and repeat with `--apply` to convert the retained configuration and definitions and upgrade the database to version 3. For version 3, preview `python scripts/migrate-docks.py --root PATH`, then repeat with `--apply` to migrate Dock references and upgrade to version 4. Startup does not migrate data or move Tasks. Keep custom hosts in separate files.

### Build on Windows

Install Git, a [Rust toolchain with edition 2024 support](./backend/Cargo.toml), Bun, and Node.js with npm. Builds and tests use `toolchain.node.version` and `toolchain.bun.version` in [herdr-bot.toml](./herdr-bot.toml) as baselines. Older versions fail the check. A newer major version produces a warning but can proceed. JavaScript bundles always target the configured Node.js baseline. Run `node scripts/check-toolchain.mjs` to check your environment.

In PowerShell, prepare a Git checkout:

```powershell
git clone https://github.com/hugosol/herdr-bot.git
cd herdr-bot
bun install --cwd=frontend --frozen-lockfile
npm --prefix pi-durable ci --engine-strict
```

To produce both ZIPs, run this command in the checkout:

```powershell
node scripts/release.mjs
```

Run `node scripts/check-release.mjs` after the build to validate both packages.

The release script takes the version from `backend/Cargo.toml` and the shared configuration, setup files, installation guide and initial `meta-data/` from `git archive HEAD`, excluding local edits and backups. It writes both ZIPs to `dist/`. Treat `dist/herdr-bot/` as disposable build output, not an installation.

### Run from source

To run in the checkout instead, build the web UI in `backend/static/`, the backend and the pi-durable CLI in `pi-durable/dist/cli.mjs`:

```powershell
npm --prefix frontend run build
cargo build --release --locked --manifest-path backend/Cargo.toml --bin herdr-bot
npm --prefix pi-durable run build
```

### Configure the source checkout

For an existing deployment, [check the data formats before upgrading](./docs/usage.md#升级前检查). Startup never imports legacy JSON history.

If the old checkout used `config.local.toml`, stop the service, back up the file and rename it to `config.toml` before starting the new version. If both files exist, compare them and merge your settings instead of overwriting either file.

From the repository root, run:

```powershell
.\backend\target\release\herdr-bot.exe --config .\herdr-bot.toml
```

Open [Config](http://127.0.0.1:18787/). First launch creates `config.toml` from the root and Suite declarations. You can open the main interface without setting the toolkit or harness directories. Before starting a terminal Agent, set `core.agent.toolkit` and the matching `core.agent.harnesses.omp` or `core.agent.harnesses.pi` directory, then restart. See [setup.md](./setup.md). Leave unused features at `/*unset*/`. The service fills gaps on restart without replacing your choices. Override shared defaults from [herdr-bot.toml](./herdr-bot.toml) locally.

| To use | Set up |
| --- | --- |
| Console in the browser | `auth_file` defaults to `${core.agent.harnesses.pi}/auth.json`. Check that it points to your existing [Pi `auth.json`](./meta-data/docs/usage.md#pi-durable-的本机认证). A plain conversation doesn't require Herdr. |
| Pi or OMP in a terminal | Install and sign in to Pi or OMP. Point the matching entry in `core.agent.harnesses` at its data directory and `core.agent.toolkit` at a [pi-pidgin](https://github.com/hugosol/pi-pidgin) checkout with dependencies installed via `bun install --frozen-lockfile`. It provides `connect-bot`. Choose a host below. |
| Chief or Maps | Configure pi-durable, then run `bun run build:native-workflow -- --outfile C:/deployment/pi-pidgin/native/durable-workflow.mjs` in pi-pidgin. Set `core.agent.pi-durable.native_workflow.module` to the [built module](./docs/usage.md#console-中的-chief-与-map-编排). Pi and OMP steps need their terminal host. Script Bots need Bun on `PATH`. |

Select a [terminal host](./docs/usage.md#选择-herdr-宿主) in `[core.agent_host]`. The source checkout defaults to App. If you still use `[core.herdr]`, record your choice and commands under `core.agent_host` before upgrading.

- **Direct**: set `active = 'direct'` for standalone Pi or OMP terminals without Herdr.
- **App**: set `active = 'app'`. Install `herdr-app` and its matching core CLI, `hc`. Open a Space named `bot-playground`.
- **TUI**: set `active = 'tui'`. Install `herdr` and run `herdr integration install pi` or `herdr integration install omp` for your harness. Open a Workspace named `bot-playground`.

If you use another name, set `workspace_name` to match it exactly.

### Start your first session

1. Open [herdr-bot](http://127.0.0.1:18787/). In **dock**, choose **登记已有目录** to register a project directory.
2. In **task**, create a normal Task with your harness and an available model. For a first run, leave the Suite and initial skill empty.
3. Choose **Launch Agent** (**发起 Agent**), select the Dock, enter your request and click **发起**. Open **agent** for Pi or OMP, or **Console** for pi-durable.

### Use a Suite

Suite authors can [declare an executable and settings per dependency](./docs/usage.md#随包配置声明) in `setup.toml` and explain installation in `setup.md`. Restart to pick up new declarations. [Bundled Tasks](./meta-data/docs/usage.md#随包-task) appear alongside root Tasks and edits go back to their source. Review the deletion preview carefully. Deleting a Suite removes its bundled Tasks but keeps external references and local settings.

For Rust, run `bun run rust:build` in pi-pidgin and select [Rust](./meta-data/suites/rust-omp/) for an OMP Task. You don't need pstack or Claude Code. Use `/rust-mode` to toggle automatic routing and `/sync-crate-skills` to generate project skills on demand. See the [Rust Suite setup](./meta-data/docs/usage.md#rust-omp) for optional tools and workspace discovery.

For pstack, run `bun run pstack:build` in pi-pidgin. In `config.toml`, set the paths for [codebase-memory-mcp](./meta-data/suites/pstack-grilling-suite-omp/mcp.json), the [language servers](./meta-data/suites/pstack-grilling-suite-omp/lsp.json) and [CodeLLDB](./meta-data/suites/pstack-grilling-suite-omp/dap.json). Set `features.suite.dap.codelldb` to the extracted VSIX directory.

The pstack Suite also requires [Matt Pocock's skills](https://github.com/mattpocock/skills) and [Oh My Wayfinder](https://github.com/hugosol/oh-my-wayfinder). In `config.toml`, set `features.suite.skills.matt_pocock` and `features.suite.skills.wayfinder` to their respective repository roots.

Restart the backend after editing TOML. Select **pstack** as the Suite for an OMP Task and launch a new Agent. Use `/skill:setup-pstack` in OMP to configure models for pstack roles.

[Deployment and upgrades](./docs/usage.md) · [Task and Suite reference](./meta-data/docs/usage.md) · [Workflow examples](./docs/example/README.md) · [Glossary](./GLOSSARY.md)
