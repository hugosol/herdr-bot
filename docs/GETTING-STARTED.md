# 在 Windows x64 上安装并初始化 herdr-bot

首次安装用 `herdr-bot-<版本>-windows-x64.zip`。已有便携版时，只用文件名以 `-update.zip` 结尾的包，按本文末尾的步骤升级。

## 1. 解压并准备 Node.js

1. 新建一个当前账户可写的空目录，例如 `D:\Apps\herdr-bot`。把安装包完整解压到这里。ZIP 没有外层目录，解压后应直接看到 `herdr-bot.exe`、`herdr-bot.toml`、`setup.toml` 和 `setup.md`。首次启动前没有 `config.toml`。不要只复制 EXE。
2. 安装 [Node.js](https://nodejs.org/)，推荐使用 LTS 版本。在新开的 PowerShell 中运行 `node --version`。即使只用网页，服务启动时也要用 Node.js 加载宿主入口。

`herdr-bot.toml` 中的 `toolchain.node.minimum_version` 是历史验证下限，不是当前版本的兼容性保证。运行时低于此版本，herdr-bot 会警告并继续尝试运行。若 Node.js 缺少原生 TypeScript 类型擦除等能力，按报错升级。

安装包已含网页 `static/`、宿主 SDK 和 `lib/pi-durable.mjs`。无需安装 Rust，也无需在安装目录执行 `npm install`。Node.js、Bun、Git、Pi、OMP、Herdr 和 pi-pidgin 均需自行准备。除 Node.js 外，按下文选择需要的工具。

## 2. 首次启动并填写 `config.toml`

1. 双击 `herdr-bot.exe`。服务在 EXE 旁生成 `config.toml`。打开 <http://127.0.0.1:18787/>。核心项未填时仅开放 **Config**，不启动会话和调度。页面打不开时，在安装目录的 PowerShell 运行 `.\herdr-bot.exe` 查看端口或静态文件错误。
2. 用文本编辑器按 `setup.md` 填写 `core.chat.toolkit`、`core.chat.agents.omp` 和 `core.chat.agents.pi` 三个目录。替换原有的 `/*unset*/`，不要重复添加同名表或键。`auth_file` 默认由 Pi 目录派生。未启用的功能可保留占位符。
3. 保存，关闭服务再启动。**Config** 显示这次启动的原值、来源和诊断。坏声明或冲突要修正对应的 `setup.toml`，填写本机值不能消除声明冲突。本机文件损坏时先从备份恢复，不要用安装包覆盖。

`herdr-bot.toml` 是升级会替换的系统配置。以下默认值不复制到本机文件。要覆盖某项，在 `config.toml` 添加对应的完整键，例如在文件开头写 `core.server.listen_addr = '127.0.0.1:19000'`，保存并重启。

- `[core]` 的 `node` 默认从 `PATH` 查找 `node`。如果服务找不到它，填绝对路径，例如 `'C:/Program Files/nodejs/node.exe'`。
- `[core.roots]` 的 `project = '.'` 指向安装目录。保留默认的 `meta_data` 和 `data`，定义保存在 `meta-data/`，Zone 登记、对话历史和运行记录保存在 `.data/`。把 `[features.roots]` 下的 `zone_parent` 改为本机已有的项目父目录，例如 `'D:/Projects'`，用于新建 Zone。
- `[core.server]` 的 `listen_addr` 默认是 `'127.0.0.1:18787'`。提示词中的 `${core.values.api_url}` 自动使用实际监听地址和端口。
- `[core.agent_host]` 的 `active` 默认是 `'direct'`。Pi 和 OMP 共用这个入口，各自在独立的 Windows 终端中运行，不需要 Herdr。

**网页没有登录验证。** 能访问服务的人可以执行脚本、修改文件和关闭主机。先保留本机监听。确需远程访问时，只监听可信网络接口，并用防火墙限制来源。不要在 TOML 或提示词中填写密钥。

## 3. 按使用方式准备工具

填好三项核心路径后，查看示例定义不要求安装全部可选工具。要在 Zone 中查看 Git 变更或操作仓库，安装 [Git for Windows](https://git-scm.com/download/win)，让服务能从 `PATH` 找到 `git`。

### 在终端中使用 Pi 或 OMP

1. 安装 [Bun](https://bun.sh/)。OMP 和脚本型 Bot 运行时需要 Bun，安装 pi-pidgin 的依赖也用 Bun。
2. 在 PowerShell 中按需执行 `npm install -g @earendil-works/pi-coding-agent` 或 `npm install -g @oh-my-pi/pi-coding-agent`。确保 `npm prefix -g` 输出的目录在服务的 `PATH` 中。先单独启动 `pi` 或 `omp`，完成登录并确认模型可用。
3. 在安装目录之外准备 [pi-pidgin](https://github.com/hugosol/pi-pidgin)。例如在 `D:\Projects` 下执行以下命令，安装 `connect-bot` 等固定扩展所需的依赖：

   ```powershell
   git clone https://github.com/hugosol/pi-pidgin.git
   cd pi-pidgin
   bun install --frozen-lockfile
   ```

4. 在 `config.toml` 的 `[core.chat]` 中把 `toolkit` 改为该仓库根目录，例如 `'D:/Projects/pi-pidgin'`。在 `[core.chat.agents]` 中把 `pi` 和 `omp` 分别指向各自的 Agent 数据目录，例如 `'C:/Users/Alice/.pi/agent'` 或 `'C:/Users/Alice/.omp/agent'`，不要填写命令路径。

在 `[core.agent_host]` 中选择终端宿主。App 和 TUI 也需要上面的 Agent 与 pi-pidgin。发起 Chat 前先打开对应宿主。

| `active` | 入口 | 额外准备 |
| --- | --- | --- |
| `'direct'` | `agent-host/direct/index.mts` | 无。自行管理终端，不能从网页定位或自动关闭窗口。 |
| `'app'` | `agent-host/herdr-app/index.mts` | 安装 Herdr App 的 `herdr-app` 和配套的 core CLI `hc`，打开名为 `bot-playground` 的 Space。 |
| `'tui'` | `agent-host/herdr-tui/index.mts` | 安装 Herdr TUI 的 `herdr`，执行 `herdr integration install pi` 或 `herdr integration install omp`，打开名为 `bot-playground` 的 Workspace。 |

如果默认容器名称不同，把对应的 `implementations.app.config` 或 `implementations.tui.config` 中的 `workspace_name` 改为实际名称。可执行文件不在 `PATH` 时，把相应的命令名改为绝对路径。

### 在 Orchestrate 中使用 pi-durable

普通网页对话不需要 Herdr、外部 Agent 进程或 pi-pidgin。准备可用的 Pi `auth.json`。`config.toml` 已包含以下设置，确认 `core.chat.agents.pi` 指向存放认证文件的目录：

```toml
[core.chat.pi-durable]
auth_file = '${core.chat.agents.pi}/auth.json'
```

也可将 `auth_file` 改为已有认证文件的绝对路径。使用 OAuth 时，服务账户需要能更新认证文件。使用自定义模型时，将 Pi 的 `models.json` 放在同一目录。若配置 `[features.server]` 的 `proxy`，pi-durable 需要 HTTP 代理，不支持 SOCKS。

要使用 chief 或 Map，按上节准备 pi-pidgin，在其根目录执行以下命令：

```powershell
bun run build:native-workflow -- --outfile D:/Tools/pi-pidgin/native/durable-workflow.mjs
```

在 `[features.chat.pi-durable.native_workflow]` 中设置 `module = 'D:/Tools/pi-pidgin/native/durable-workflow.mjs'`，路径与输出文件一致。含 Pi 或 OMP 节点的流程仍需相应的终端配置。脚本型 Bot 要能从 `PATH` 找到 `bun.exe`。

## 4. 启动并发起第一次对话

1. 双击 `herdr-bot.exe`。如需查看报错，在安装目录的 PowerShell 中运行 `.\herdr-bot.exe`。默认先读取 EXE 旁的 `herdr-bot.toml`，仅在文件不存在时查找当前工作目录下的同名文件。显式指定 `--config` 时优先读取指定的**系统配置**，例如 `D:\Apps\herdr-bot\herdr-bot.exe --config D:\Apps\herdr-bot\herdr-bot.toml`。
2. 打开 <http://127.0.0.1:18787/>。在 **config** 中核对两份 TOML。修改配置或宿主代码后重启服务。
3. 在 **zone** 中点 **登记已有目录**，登记一个本机项目目录。在 **task** 中新建普通 Task，选择已配置的 Agent 和可用的模型。第一次先不选 Suite 或初始 Skill。
4. 点击 **发起 Chat**，选中 Zone，输入要求并点 **创建**。Pi 和 OMP 的会话在 **chat** 中查看，pi-durable 对话在 **Orchestrate** 中查看。终端已打开但会话未接入时，先检查 `toolkit` 和 `connect-bot`，不要重复发起。

使用自带 Task、Trigger、Bot、Map 或 Suite 前，先检查 **Task prompt** 中的示例绝对路径、模型、Zone ID、脚本命令和外部依赖。按本机情况修改 `meta-data/` 中的定义与 `config.toml` 中的 `[features.suite.*]` 路径。安装包不提供第三方技能、MCP 服务或语言服务器。使用 **server** 的固定操作前，先核对 `[features.operations]` 的 `streaming` 目录及其中的批处理文件。

## 管理 Suite 和 Task

将可信的 Suite 放在 `meta-data/suites/<id>/`。创建 Suite 不会生成声明。作者可手建 `setup.toml`，只声明该包和随包 Task 需要的 `features` 键，在 `setup.md` 说明安装和填写方法。重启后只补缺，不覆盖已填值。工具需要单独安装。

新建 Task 写入 `meta-data/tasks.json`。包内 `tasks.json` 与根文件统一分组，编辑和删除只改来源文件。运行时选择的 Suite 不决定存放位置。ID 重复或文件损坏时，按 **Config** 的路径和位置修复，重新读取 Task 即可。

删除 Suite 前核对预览。取消不会改文件。确认会移除包内 Task、声明和受管定义，保留包外引用者、本机配置与历史。包外引用失效后需改选 Suite 或恢复包。

## 自定义终端宿主

在 `agent-host/` 新建 `my-host.mts`。只需定义 `launch.command`，不必修改 `lib/`。以下示例让 Windows Terminal 在指定目录打开新标签页：

```ts
import { defineAgentHost } from '../lib/agent-host-sdk.mjs';

export default defineAgentHost({
    launch: {
        command: ({ cwd, title, agent }) => ['wt.exe', 'new-tab', '-d', cwd, '--title', title, agent.command],
    },
});
```

命令数组的第一项是可执行文件，后面每项是一个参数。不要拼接 shell 字符串。把 `agent.command` 放在终端接受程序和参数的位置。SDK 在目标终端内启动 Pi 或 OMP，透传参数及环境，并独立取得进程信息。终端须能在本机按指定目录运行该命令。需要独立系统终端时，参考 `agent-host/direct/seams.mts`，返回 `{ argv: agent.executable, options: { terminal: true } }`。后端使用请求中的工作目录和环境，追加本次启动参数，不要重复拼接 `agent.args`。独立终端没有控制命令的输出，不调用 `map` 或 `observe`。

CLI 成功退出后，`launch.map` 可以从 `{ stdout, stderr }` 或按需解析的 `json` 返回 `{ target: { paneId: stdout.trim() } }`。`target` 必须能用 JSON 保存。可选的 `focus.command` 和 `close.command` 接收 `{ target, config }`，可用各自的 `map` 返回布尔值。只有能可靠识别目标并确认操作结果时才声明控制能力。可选的 `validateConfig` 在加载时校验私有配置。

`agent-host/seams.d.mts` 按调用顺序列出可用步骤。每个内置目录中，`index.mts` 是入口，`seams.mts` 用 `satisfies AgentHostSeams` 检查本宿主实现的步骤。先看 `direct/` 的独立终端启动，需要定位和关闭时再看 `herdr-tui/` 和 `herdr-app/`。

第三方仍可只写一个 `.mts`。最少提供 `launch.command`；声明定位或关闭时，也要提供该操作的 `command`。其他步骤均可省略。

| 步骤 | 何时调用 | 内置示例 |
|---|---|---|
| `validateConfig` | 加载宿主时 | 检查私有配置 |
| `launch.prepare` | 发启动命令前 | TUI 创建 Tab，App 选择 Space |
| `launch.command` | 准备完成后 | 构造命令，默认执行本地 CLI；Direct 选择独立系统终端 |
| `launch.observe` | 启动命令发出后，可与命令并行 | TUI 查询前台进程，App 核对终端与 core |
| `launch.map` | 命令成功返回时 | 提取目标或启动结果，供正在等待回执的 `observe` 使用 |
| `focus.verify`、`close.verify` | 发控制命令前 | 核对目标归属和关闭范围 |
| `focus.command`、`close.command` | 核验通过后 | 构造定位或关闭命令 |
| `focus.map`、`close.map` | 命令成功返回时 | 判断宿主是否接受操作 |
| `focus.confirm`、`close.confirm` | 收到成功回执后 | 确认焦点已改变或原进程已退出 |

在 Windows 上，npm 安装的 `pi.cmd`、`omp.cmd` 会转调 Node 或 Bun。SDK 从安装包的 `bin` 字段解析同一个 CLI 入口，直接启动运行时，避免命令解释器改写参数，也便于核验进程归属。

原生管理 agent 的 CLI 可以把 `agent.kind` 和 `agent.args` 分别放在命令的不同位置。这种方式须从可信回执映射实际 agent 的 `pid`，不能用终端 CLI 的 PID 或标签页 ID 代替。类型见 `lib/agent-host-sdk.d.mts`。只加载可信代码，宿主与服务账户权限相同。升级会覆盖三个内置目录和接口清单。

在 `config.toml` 已有的 `[core.agent_host]` 表中修改 `active` 并新增入口，然后重启：

```toml
active = 'my-host'
implementations.my-host.entry = '${core.roots.project}/agent-host/my-host.mts'
```

## 升级并保留数据

1. 停止服务，备份安装目录和另行配置的数据目录。若改过内置入口，先按上节把改动存到独立文件。不要用安装包覆盖已有目录。
2. 把 `herdr-bot-<版本>-windows-x64-update.zip` 解压到空目录，先按下文在副本预览离线迁移。跨越本次配置与 Task 布局变更的旧部署，须在覆盖前完成核对。**解压不会迁移旧键或搬移 Task。**
3. 将审核通过的本机文件、修改和新增的定义放回对应位置，再将升级包覆盖到安装目录，不删除其他文件。升级包替换程序、`herdr-bot.toml`、根 `setup.toml` 和 `setup.md`、本指南、`static/`、`lib/` 和内置宿主。它不含 `config.toml`、`meta-data/`、`.data/` 或自定义宿主。不要用旧主配置覆盖新的 `herdr-bot.toml`。将必要的定制作为本机覆盖。若仍使用 `core.herdr`，先把选择、工作区和命令写入本机 `core.agent_host`。若仍使用 `core.chat.pi-durable.node`，改为本机 `core.node` 并移除旧字段。这两项不在离线工具的四项键迁移范围内。旧 Suite 不会自动获得声明；如需引入新版包文件，另解压安装包，逐项比较后合并，避免复制同 ID 的 Task。
4. 运行数据只配置 `[core.roots]` 的 `data`。从旧配置中删除 `data_directory`、`sessions.history_file`、`zones.registry_file`、`scheduler.run_directory`、`core.roots.suite_resources`、`suites.generated_directory` 和 `core.chat.pi-durable.data_directory`。如曾自定义路径，停服核对后将数据放到运行目录下的 `zones.json`、`workflow-runs/`、`suites/`、`pi-durable-native/` 及 `session-history.*` 等约定位置。不要覆盖已有数据。
5. **保留旧普通 Chat 历史时**，在启动前从安装目录运行 `.\import-chat-history.exe --data-directory 'D:\Apps\herdr-bot\.data'`（使用实际运行目录）。只导入版本 1 的 `session-history.json`，核对跳过的记录及 `archive/` 下的时间戳备份。历史表非空会拒绝导入，提交后归档失败不要再次导入。服务启动只会在缺库时创建空库，不会主动导入或恢复旧历史。
6. 重新启动，核对 **Config**、Task、Bot 引用、Zone 和历史。新声明可能补齐缺键，不会替换已有选择。不要分享本机配置、认证文件、运行记录或备份。

### 在停服副本迁移配置与随包 Task

关闭服务及其他写入者。在受限目录准备独立副本，保留旧 `herdr-bot.toml`、`config.toml`、已有的根 `setup.toml` 和 `meta-data/` 下的 `tasks.json`、`task-options.toml`、`suites/`、`bots/`、`workflow-maps/`。自定义布局先把对应定义放到这些位置并记下原位置。不要复制凭据、数据库或历史。以下命令在解压出的升级包目录运行。两个绝对目录不得互相包含，备份目录必须是新目录。

```powershell
$tool = '.\migrate-distributed-configuration.exe'
$paths = @('--root', 'D:/migration/copy', '--backup-directory', 'D:/migration/originals')
& $tool @paths
```

默认仅预览。核对文件和 ID。工具将 streaming、zone_parent、myhub、原生工作流模块从 `core` 迁到 `features`，同步更新引用，移除手填地址。只移动原清单中仍在根文件的 Task，按 ID 追加到目标包。冲突、重号、损坏或缺少目标包时先处理问题，不要强行覆盖。如果无需变更，跳过应用。否则输入预览给出的版本：

```powershell
$revision = Read-Host '输入核对过的 revision'
& $tool @paths --apply $revision --confirm-stopped
& $tool @paths
```

确认复查无需变更，再按升级步骤继续。中断时保持停服。要回退副本，执行 `& $tool @paths --restore $revision --confirm-stopped`，核对原始内容。若目标或备份已变化，工具会拒绝覆盖。已经替换安装目录时，须从停服前的完整备份还原配套程序、配置、定义及数据，不能只退回副本。
