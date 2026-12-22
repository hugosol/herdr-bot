# herdr-bot

[English](./README.md)

herdr-bot 帮你组织和复用 Agent 工作流。它是一个 **Harness of Harnesses**，在 Windows 上统一管理 [Pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) 和 [oh-my-pi（OMP）](https://www.npmjs.com/package/@oh-my-pi/pi-coding-agent) 会话。

和 Agent 磨合出一套顺手的做法后，你可以把它存成一个 **Task**。下次换个仓库，选中这个 Task 就能开始。想借鉴别人的经验，可以装上他们写的 Skill 和扩展，按需加载到指定会话里。你不用把每个工具都装进全局配置，也能让每次会话都有干净的工具环境。

[Windows x64 发布版安装与初始化](./docs/GETTING-STARTED.md) · [从源码构建](#在-windows-上编译) · [看看现成的 Task](./meta-data/tasks.json) · [浏览 Suite](./meta-data/suites/)

## 你能用它做什么？

### 给这一次 OMP 会话装上 pstack

[准备好本机工具](#使用-suite)后，给一个 OMP Task 选上 [pstack Suite](./meta-data/suites/pstack-grilling-suite-omp/)，就能一起加载 pstack 的 Skill、OMP 扩展和 `codebase-memory-mcp` 服务。在会话里输入 `/poteto-mode`，就可以切换 pstack 的工程规则。其他 Task 照旧使用各自的工具集。

仓库里有两个[现成的 Task](./meta-data/tasks.json)，用的是同一套 [pstack-grilling-suite](./meta-data/suites/pstack-grilling-suite-omp/suite.json)，开场却很不一样。

- **pstack** 先调用 `grill-with-docs`，逐轮问清需求，记下讨论中做出的决定。
- **对话式架构重构** 先调用 `improve-codebase-architecture`。这个 Task 还记住了一个偏好：直接在对话里展示候选方案，不生成 HTML 报告。

Suite 决定有哪些工具可用，Task 记住你习惯怎么用它们。

### 同时管理多个会话

在 Herdr App 或 Herdr TUI 里同时开几个 Pi、OMP 会话。打开 **agent**，看看哪些还在工作，定位到对应终端，或恢复之前的对话。想核对 Agent 改了什么，去 **dock** 浏览文件、查看 Git 差异。

### 一键运行日常流程，或让它定时执行

把 TypeScript 脚本和 Agent 会话编成固定流程，下次就能一次发起。[GitHub 仓库拉取与探索](./meta-data/workflow-maps/github-repository-exploration.json) 先用脚本通过 SSH 浅克隆仓库、登记目录，再在新仓库里打开一个 OMP 会话。接下来，你就可以直接问它代码是怎么工作的。

用 [Trigger](./meta-data/docs/usage.md#trigger-页面) 设置在服务启动时、指定时刻或按 cron 周期调用 Bot，也可以给会话发消息。仓库自带的[启动规则](./meta-data/triggers.json)会让 Pi 把当月 GitHub Trending 榜单和本地仓库做对比，只列出还没拉取的项目，不自动克隆。示例规则默认关闭。

## 为什么用 Web？

仓库、工具和会话都留在 Windows 主机上。在同一局域网里，掏出手机打开网页，就能发起 Task、查看代码差异、处理工作流审批。需要直接操作终端时，配合 Herdr App 客户端，或通过 SSH 连上主机使用 Herdr TUI。

允许局域网访问后，手机打开 `http://herdr-bot.local:18787/`，也可以用主机的局域网 IP。出门在外，把手机和主机接入同一个 [Tailscale](https://tailscale.com/) 私有网络，换用主机的 Tailscale IP 和相同端口，不用把端口暴露到公网。

> **只允许可信设备访问。** 网页没有登录验证。能访问服务的人可以启动 Agent、执行脚本、修改 Git 仓库，甚至关闭主机。首次运行只监听本机。需要远程访问时，用监听地址和防火墙规则限制访问范围。

## 核心原语

**Everything is a Task.** 先想清楚你希望怎样开始一次会话。把这个选择保存下来，就可以换个仓库再用，给它换一套工具，或者把它放进更长的工作流。

| 原语 | 你可以决定什么 |
| --- | --- |
| Task | 选择 Harness、模型、固定指示、初始 Skill 和可选的 Suite。同一个 Task 可以反复使用，每次发起一个新的 Agent。 |
| Agent | 有持久身份的对话。通过 `connect-bot` 接入时，一个 Agent 可包含多个原生会话。恢复时选择具体会话。 |
| Harness | 运行 Agent 的程序。根据 Task 的用途选择 Pi、OMP 或 pi-durable。 |
| Suite | 会话加载哪些 Skill、MCP 服务和扩展。每套工具集只适用于 Pi 或 OMP 其中一种。 |
| Dock | 在哪里工作。登记本机目录，管理其中的 Git 仓库，发起会话时用它作为工作目录。 |
| Bot | 哪些能力可以复用。把 Task、TypeScript 脚本或工作流封装成 Bot，既能单独调用，也能组合成流程。 |
| Scheduler | 多个 Bot 如何协作。用一张 **Map** 定义步骤、依赖和交接方式。Map 还可以调用另一张 Map。 |
| Console | 在哪里对话和调度。你可以让 **chief** 先问清需求、推荐合适的 Bot，经你确认后再委派工作，在这里跟进进展。 |

## 可中断、可恢复的调度

工作流不用一直开着。**pi-durable** 会保存调度链，包括嵌套的 Map。你可以随时关闭服务，之后重新启动，在 **Console → 历史** 点 **Resume** 接着做。想看某个步骤进行到了哪里，可以进入子 Map 查看，再回到上一级。

例如，[创建 Task](./meta-data/workflow-maps/create-task-v2.json) 会调用[创建 Bot](./meta-data/workflow-maps/create-bot-v2.json)，让其他工作流也能使用这个新 Task。即使你在中途改了 Map，恢复时，已经发起的调用仍沿用当时的定义。

## 自举

自举，就是一个系统可以用自己的规则和工具扩展自身的能力。在 herdr-bot 里，创建工作流这件事本身，也可以是一条工作流。

- `meta-task` 组里的 **Task 创建者** 会和你确认职责、输入、交付物和权限，把讨论结果保存为可复用的 Task。
- `meta-map` 组里的[创建map](./meta-data/workflow-maps/plan_workflow.json) 会把需求变成一张 Map，逐步优化各个节点的提示词。新流程保存后，你可以先检查，再决定什么时候运行。

你还可以用 herdr-bot 改进它自己。把 herdr-bot 源码目录登记为 Dock，发起 **taste-skill页面重构**。这个开发用的 Task 会借助 [taste-skill Suite](./meta-data/suites/taste-skill-omp/) 检查和重做页面，同时考虑电脑与手机上的体验。和其他代码改动一样，你可以先看差异，再决定是否保留。

## 分享你的工作流

想把 pstack 的配置分享给别人？把 [`pstack-grilling-suite-omp/`](./meta-data/suites/pstack-grilling-suite-omp/) 整个目录复制到对方的 `meta-data/suites/` 下，保留目录名，已有 Task 就能按原来的 ID 找到它。对方在自己的机器上准备工具、配置路径即可。

要分享整条流程，可以把 [Map 和配套材料](./meta-data/workflow-maps/)、引用的 [Bot](./meta-data/bots/)、[脚本](./meta-data/scripts/) 和 Suite 一起放进 Git 仓库或压缩包。只附上包内 `tasks.json` 没有的[根 Task](./meta-data/tasks.json)，每个 ID 只保留一份。列出需要登记的 Dock ID 和外部依赖。

分享前检查命令、提示词和敏感信息。不要打包自己的 `config.toml`、`config.local.toml`、`.data/` 或认证文件。详见[复制一个 Suite 到另一台机器](./docs/usage.md#复制一个-suite-到另一台机器)。

## 构建与运行

### 安装 Windows x64 发布版

[Console 中的 pi-durable 对话](./docs/usage.md#console-平台支持与工具权限)目前仅支持 Windows，Linux 尚未适配或验收。

将 `herdr-bot-<版本>-windows-x64.zip` 解压到空目录。双击 `herdr-bot.exe` 生成 `config.toml`，打开 **Config**，按[安装与初始化指南](./docs/GETTING-STARTED.md)配置要用的功能。未指定 `--config` 时，服务先查找 EXE 旁的 `herdr-bot.toml`，文件不存在时再查找当前工作目录。发布版默认使用 Direct，只监听 `127.0.0.1:18787`。EXE 旁也有同一份 `GETTING-STARTED.md`。

另装 Node.js，推荐使用 LTS 版本。低于 `toolchain.node.minimum_version` 时服务会警告并继续尝试运行，缺少原生 TypeScript 支持等能力时仍会报错。安装包已含 pi-durable 及其 npm 依赖。终端会话需另装 Pi 或 OMP，并用 Bun 准备 pi-pidgin。运行 OMP 和脚本型 Bot 也需要 Bun。Direct 不依赖 Herdr，App 需要 `herdr-app` 和 `hc`，TUI 需要 `herdr`。Git 操作需要安装 Git。

升级前停止服务及其他写入者并备份，先按[升级指南](./docs/GETTING-STARTED.md#升级并保留数据)核对数据格式，再用 `herdr-bot-<版本>-windows-x64-update.zip` 覆盖安装目录。两个 ZIP 都不含本机配置，只有安装包带 `meta-data/`。升级包会替换产品文件和三个内置宿主，保留用户定义和 `.data/`，不会自动迁移或移动 Task。版本 1 的数据库须先用源码提交 `75dc3d07` 中的 `migrate-orchestrate-history` 在独立副本上升级并核对历史。保留的旧 Task 和 Trigger 定义用 `migrate-chat-names` 离线移除命名规则；旧本机配置和 Suite 声明用 `migrate-config` 迁移。最后用 Python 3.11 或更高版本执行 `python scripts/migrate-agents.py --root PATH`，把 `PATH` 换成安装目录。核对预览后追加 `--apply`，转换配置与定义并将数据库升至版本 3。版本 3 的安装运行 `python scripts/migrate-docks.py --root PATH`，核对后追加 `--apply`，转换 Dock 引用并升至版本 4。定制宿主请另存为新文件。

### 在 Windows 上编译

安装 Git、支持 [Rust 2024 edition](./backend/Cargo.toml) 的工具链、Bun 和带 npm 的 Node.js。构建和测试以 [herdr-bot.toml](./herdr-bot.toml) 的 `toolchain.node.version`、`toolchain.bun.version` 为基准。低于基准时停止，主版本更高时警告并继续。打包的 JavaScript 始终以 Node.js 基准版本为编译目标。用 `node scripts/check-toolchain.mjs` 单独检查当前环境。

在 PowerShell 中准备 Git 仓库和依赖：

```powershell
git clone https://github.com/hugosol/herdr-bot.git
cd herdr-bot
bun install --cwd=frontend --frozen-lockfile
npm --prefix pi-durable ci --engine-strict
```

要生成安装包和升级包，在仓库根目录执行：

```powershell
node scripts/release.mjs
```

构建完成后，运行 `node scripts/check-release.mjs` 检查两个发布包。

发布脚本从 `backend/Cargo.toml` 读取版本号，用 `git archive HEAD` 提取共享配置、根声明与说明、安装指南及初始 `meta-data/`，不包含未提交的本机修改和备份。两个 ZIP 输出到 `dist/`。`dist/herdr-bot/` 是可重建的构建产物，不要把它当作安装目录。

### 从源码运行

如果要直接在仓库中运行，改用以下命令构建网页 `backend/static/`、后端和 Console 使用的 `pi-durable/dist/cli.mjs`：

```powershell
npm --prefix frontend run build
cargo build --release --locked --manifest-path backend/Cargo.toml --bin herdr-bot
npm --prefix pi-durable run build
```

### 配置源码环境

旧部署先做[升级前检查](./docs/usage.md#升级前检查)。服务启动不会自动导入旧历史 JSON。

旧源码版使用 `config.local.toml` 时，停服备份后将它重命名为 `config.toml`。若目标已存在，先核对两份文件，不要覆盖。

在仓库根目录执行：

```powershell
.\backend\target\release\herdr-bot.exe --config .\herdr-bot.toml
```

打开 [Config](http://127.0.0.1:18787/)。首次启动按部署根与 Suite 声明生成 `config.toml`。不填 toolkit、OMP 和 Pi 目录也可进入主界面。使用终端对话前，按[填写说明](./setup.md)设置 toolkit 和对应 Harness 的目录，保存后重启。不用的功能保留 `/*unset*/`。再次启动只补缺，不覆盖已填值。要修改 [herdr-bot.toml](./herdr-bot.toml) 中的共享默认值，在本机文件覆盖对应键。

| 你想做什么 | 需要准备什么 |
| --- | --- |
| 在 Console 里直接对话 | `auth_file` 默认是 `${core.agent.harnesses.pi}/auth.json`，请确认它指向已有的 [Pi `auth.json`](./meta-data/docs/usage.md#pi-durable-的本机认证)。普通对话不依赖 Herdr。 |
| 在终端里运行 Pi 或 OMP | 安装并登录要用的 Harness，在 `core.agent.harnesses` 下填好对应目录。获取 [pi-pidgin](https://github.com/hugosol/pi-pidgin)，在其根目录执行 `bun install --frozen-lockfile`，将 `core.agent.toolkit` 指向该目录。它提供 `connect-bot` 扩展。再按下方说明选择终端宿主。 |
| 使用 chief 或 Map | 配好 pi-durable 后，在 pi-pidgin 根目录执行 `bun run build:native-workflow -- --outfile C:/deployment/pi-pidgin/native/durable-workflow.mjs`，将 `core.agent.pi-durable.native_workflow.module` 指向[构建出的模块](./docs/usage.md#console-中的-chief-与-map-编排)。Pi 和 OMP 节点仍需要终端宿主。脚本 Bot 需要 `PATH` 中有 Bun。 |

在 `[core.agent_host]` 中选择[终端宿主](./docs/usage.md#选择-herdr-宿主)。源码版默认使用 App。仍在使用 `[core.herdr]` 的部署，请在升级前把宿主选择及命令显式写入 `core.agent_host`。

- **Direct**：设置 `active = 'direct'`。Pi 和 OMP 使用独立终端，不需要 Herdr。
- **App**：设置 `active = 'app'`。安装 `herdr-app` 和配套的 core 命令行工具 `hc`，打开名为 `bot-playground` 的 Space。
- **TUI**：设置 `active = 'tui'`。安装 `herdr`，按所用 Harness 执行 `herdr integration install pi` 或 `herdr integration install omp`，打开名为 `bot-playground` 的 Workspace。

如果使用其他名字，把 `workspace_name` 改成完全相同的名称。

### 发起第一次会话

1. 打开 [herdr-bot](http://127.0.0.1:18787/)，进入 **dock → 登记已有目录**，登记一个项目目录。
2. 在 **task** 创建普通 Task，选好 Harness 和可用的模型。第一次可以先不选 Suite 和初始 Skill。
3. 点击 **发起 Agent**，选择 Dock，填入本次要求，点击 **发起**。Pi 和 OMP 会话在 **agent** 中查看，pi-durable 对话在 **Console** 中查看。

### 使用 Suite

作者可在 `setup.toml` 中[按依赖声明入口和关联配置](./docs/usage.md#随包配置声明)，在 `setup.md` 中说明安装方法。重启后补齐新声明的配置键。[随包 Task](./meta-data/docs/usage.md#随包-task) 和根 Task 一起显示，编辑写回原文件。删除 Suite 前请核对预览。确认后包内 Task 一并删除，包外引用和本机配置保留。

要用 Rust，在 pi-pidgin 根目录执行 `bun run rust:build`，再给 OMP Task 选择 [Rust](./meta-data/suites/rust-omp/)。不需要 pstack 或 Claude Code。在 Agent 中用 `/rust-mode` 切换自动路由，用 `/sync-crate-skills` 按需生成项目技能。外部工具和 workspace 技能发现规则见 [Rust Suite 配置](./meta-data/docs/usage.md#rust-omp)。

要用 pstack，在 pi-pidgin 根目录执行 `bun run pstack:build`。在 `config.toml` 中填好 [codebase-memory-mcp](./meta-data/suites/pstack-grilling-suite-omp/mcp.json)、[语言服务器](./meta-data/suites/pstack-grilling-suite-omp/lsp.json)和 [CodeLLDB](./meta-data/suites/pstack-grilling-suite-omp/dap.json) 的路径。将 `features.suite.dap.codelldb` 指向 VSIX 解压目录。

pstack Suite 还需要 [Matt Pocock 的技能集](https://github.com/mattpocock/skills)和 [Oh My Wayfinder](https://github.com/hugosol/oh-my-wayfinder)。在 `config.toml` 中，将 `features.suite.skills.matt_pocock` 和 `features.suite.skills.wayfinder` 分别指向这两个仓库的根目录。

修改 TOML 后重启后端。给一个 OMP Task 选择名为 **pstack** 的 Suite，发起新 Agent。需要给 pstack 的角色分配模型时，在 OMP 中使用 `/skill:setup-pstack`。

[部署与升级](./docs/usage.md) · [Task 与 Suite 参考](./meta-data/docs/usage.md) · [工作流样例](./docs/example/README.md) · [术语表](./GLOSSARY.md)
