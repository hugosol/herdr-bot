# 在 Windows x64 上安装并初始化 herdr-bot

首次安装用 `herdr-bot-<版本>-windows-x64.zip`。已有发布版时，只用文件名以 `-update.zip` 结尾的包，按本文末尾的步骤升级。

## 1. 解压并准备 Node.js

1. 新建一个当前账户可写的空目录，例如 `D:\Apps\herdr-bot`。把安装包完整解压到这里。ZIP 没有外层目录，解压后应直接看到 `herdr-bot.exe`、`herdr-bot.toml`、`setup.toml` 和 `setup.md`。首次启动前没有 `config.toml`。不要只复制 EXE。
2. 安装 [Node.js](https://nodejs.org/)，推荐使用 LTS 版本。在新开的 PowerShell 中运行 `node --version`。即使只用网页，服务启动时也要用 Node.js 加载宿主入口。

`herdr-bot.toml` 中的 `toolchain.node.minimum_version` 是历史验证下限，不是当前版本的兼容性保证。运行时低于此版本，herdr-bot 会警告并继续尝试运行。若 Node.js 缺少原生 TypeScript 类型擦除等能力，按报错升级。

安装包已含网页 `static/`、宿主 SDK 和 `lib/pi-durable.mjs`。无需安装 Rust，也无需在安装目录执行 `npm install`。Node.js、Bun、Git、Pi、OMP、Herdr 和 pi-pidgin 均需自行准备。除 Node.js 外，按下文选择需要的工具。

## 2. 首次启动并填写 `config.toml`

1. 双击 `herdr-bot.exe`。服务在 EXE 旁生成 `config.toml`。打开 <http://127.0.0.1:18787/>。不填写对话目录也能打开主界面。若只能访问 **Config**，查看「阻止正常启动」中的原因，检查本机文件格式和 Node.js 入口。页面打不开时，在安装目录的 PowerShell 运行 `.\herdr-bot.exe` 查看端口或静态文件错误。
2. 按 `setup.md` 填写要用的目录。终端对话需要 `core.agent.toolkit` 和对应的 `core.agent.harnesses.omp` 或 `core.agent.harnesses.pi`。替换原有的 `/*unset*/`，不要重复添加同名表或键。`auth_file` 默认由 Pi 目录派生。未启用的功能可保留占位符。
3. 保存，关闭服务再启动。**Config** 显示这次启动的原值、来源和诊断。坏声明或冲突要修正对应的 `setup.toml`，填写本机值不能消除声明冲突。本机文件损坏时先从备份恢复，不要用安装包覆盖。

**Config** 中的星号标记依赖声明中的「启动必需」。默认标记 Node.js、Pi 和 toolkit，不标记 OMP。星号不会触发检测，也不决定能否启动。后端仍会单独运行 Node.js 并检查所需能力。

`herdr-bot.toml` 是升级会替换的系统配置。以下默认值不复制到本机文件。要覆盖某项，在 `config.toml` 添加对应的完整键，例如在文件开头写 `core.server.listen_addr = '127.0.0.1:19000'`，保存并重启。

- 服务默认从 `PATH` 查找 `node`。要指定文件，在 `config.toml` 的 `[environment.core.node.executable]` 下分两行填写 `type = 'file'` 和 `entry = 'C:/Program Files/nodejs/node.exe'`。也可改用 `type = 'command'` 和 `command = 'node-dev'`。两种写法只选一种，换成本机实际入口。无效时不会回退。
- `[core.roots]` 的 `project = '.'` 指向安装目录。保留默认的 `meta_data` 和 `data`，定义保存在 `meta-data/`，Dock 登记、对话历史和运行记录保存在 `.data/`。把 `[core.roots]` 下的 `dock_parent` 改为本机已有的项目父目录，例如 `'D:/Projects'`，用于新建 Dock。
- `[core.server]` 的 `listen_addr` 默认是 `'127.0.0.1:18787'`。提示词中的 `${core.values.api_url}` 自动使用实际监听地址和端口。
- `[core.agent_host]` 的 `active` 默认是 `'direct'`。Pi 和 OMP 共用这个入口，各自在独立的 Windows 终端中运行，不需要 Herdr。

**网页没有登录验证。** 能访问服务的人可以执行脚本、修改文件和关闭主机。先保留本机监听。确需远程访问时，只监听可信网络接口，并用防火墙限制来源。不要在 TOML 或提示词中填写密钥。

## 3. 按使用方式准备工具

查看示例定义无需安装全部可选工具。要在 Dock 中查看 Git 变更或操作仓库，安装 [Git for Windows](https://git-scm.com/download/win)，让服务能从 `PATH` 找到 `git`。

### 在终端中使用 Pi 或 OMP

1. 安装 [Bun](https://bun.sh/)。OMP 和脚本型 Bot 运行时需要 Bun，安装 pi-pidgin 的依赖也用 Bun。
2. 在 PowerShell 中按需执行 `npm install -g @earendil-works/pi-coding-agent` 或 `npm install -g @oh-my-pi/pi-coding-agent`。确保 `npm prefix -g` 输出的目录在服务的 `PATH` 中。先单独启动 `pi` 或 `omp`，完成登录并确认模型可用。
3. 在安装目录之外准备 [pi-pidgin](https://github.com/hugosol/pi-pidgin)。例如在 `D:\Projects` 下执行以下命令，安装 `connect-bot` 等固定扩展所需的依赖：

   ```powershell
   git clone https://github.com/hugosol/pi-pidgin.git
   cd pi-pidgin
   bun install --frozen-lockfile
   ```

4. 在 `config.toml` 的 `[core.agent]` 中把 `toolkit` 改为该仓库根目录，例如 `'D:/Projects/pi-pidgin'`。在 `[core.agent.harnesses]` 中把 `pi` 和 `omp` 分别指向各自的原生数据目录，例如 `'C:/Users/Alice/.pi/agent'` 或 `'C:/Users/Alice/.omp/agent'`，不要填写命令路径。

在 `[core.agent_host]` 中选择终端宿主。App 和 TUI 也需要上面的 Harness 与 pi-pidgin。发起 Agent 前先打开对应宿主。

| `active` | 入口 | 额外准备 |
| --- | --- | --- |
| `'direct'` | `agent-host/direct/index.mts` | 无。自行管理终端，不能从网页定位或自动关闭窗口。 |
| `'app'` | `agent-host/herdr-app/index.mts` | 安装 Herdr App 的 `herdr-app` 和配套的 core CLI `hc`，打开名为 `bot-playground` 的 Space。 |
| `'tui'` | `agent-host/herdr-tui/index.mts` | 安装 Herdr TUI 的 `herdr`，执行 `herdr integration install pi` 或 `herdr integration install omp`，打开名为 `bot-playground` 的 Workspace。 |

如果默认容器名称不同，把对应的 `implementations.app.config` 或 `implementations.tui.config` 中的 `workspace_name` 改为实际名称。可执行文件不在 `PATH` 时，把相应的命令名改为绝对路径。

### 在 Console 中使用 pi-durable

普通网页对话不需要 Herdr、外部 Pi 或 OMP 进程或 pi-pidgin。准备可用的 Pi `auth.json`。`config.toml` 已包含以下设置，确认 `core.agent.harnesses.pi` 指向存放认证文件的目录：

```toml
[core.agent.pi-durable]
auth_file = '${core.agent.harnesses.pi}/auth.json'
```

也可将 `auth_file` 改为已有认证文件的绝对路径。使用 OAuth 时，服务账户需要能更新认证文件。使用自定义模型时，将 Pi 的 `models.json` 放在同一目录。若配置 `[core.server]` 的 `proxy`，pi-durable 需要 HTTP 代理，不支持 SOCKS。

要使用 chief 或 Map，按上节准备 pi-pidgin，在其根目录执行以下命令：

```powershell
bun run build:native-workflow -- --outfile D:/Tools/pi-pidgin/native/durable-workflow.mjs
```

在 `[core.agent.pi-durable.native_workflow]` 中设置 `module = 'D:/Tools/pi-pidgin/native/durable-workflow.mjs'`，路径与输出文件一致。含 Pi 或 OMP 节点的流程仍需相应的终端配置。脚本型 Bot 要能从 `PATH` 找到 `bun.exe`。

## 4. 启动并发起第一次对话

1. 双击 `herdr-bot.exe`。如需查看报错，在安装目录的 PowerShell 中运行 `.\herdr-bot.exe`。默认先读取 EXE 旁的 `herdr-bot.toml`，仅在文件不存在时查找当前工作目录下的同名文件。显式指定 `--config` 时优先读取指定的**系统配置**，例如 `D:\Apps\herdr-bot\herdr-bot.exe --config D:\Apps\herdr-bot\herdr-bot.toml`。
2. 打开 <http://127.0.0.1:18787/>。在 **config** 中核对两份 TOML。修改配置或宿主代码后重启服务。
3. 在 **dock** 中点 **登记已有目录**，登记一个本机项目目录。在 **task** 中新建普通 Task，选择已配置的 Harness 和可用的模型。第一次先不选 Suite 或初始 Skill。
4. 点击 **发起 Agent**，选中 Dock，输入要求并点 **发起**。Pi 和 OMP 的会话在 **agent** 中查看，pi-durable 对话在 **Console** 中查看。终端已打开但会话未接入时，先检查 `toolkit` 和 `connect-bot`，不要重复发起。

使用自带 Task、Trigger、Bot、Map 或 Suite 前，先检查 **Task prompt** 中的示例绝对路径、模型、Dock ID、脚本命令和外部依赖。按本机情况修改 `meta-data/` 中的定义与 `config.toml` 中的 `[features.suite.*]` 路径。安装包不提供第三方技能、MCP 服务或语言服务器。使用 **server** 的固定操作前，先核对 `[core.operations]` 的 `streaming` 目录及其中的批处理文件。

## 管理 Suite 和 Task

将可信的 Suite 放在 `meta-data/suites/<id>/`。创建 Suite 不会生成声明。作者可手建 `setup.toml`，按 `features` 依赖声明程序和关联配置，在 `setup.md` 说明安装和填写方法。重启后只补缺，不覆盖已填值。工具需要单独安装。

例如，下列 Suite 额外需要 Git，并使用一个 Python 解释器：

```toml
dependencies = ['core.git']

[features.ok-use.python.executable]
type = 'file'
entry = '${features.suite.repositories.ok_use}/.venv/Scripts/python.exe'
check_params = ['--version']

[features.ok-use.python.config]
features.suite.repositories.ok_use = '/*unset*/'
```

在 `config.toml` 填写 `features.suite.repositories.ok_use`。`mcp.json` 用 `"command": "${environment.features.ok-use.python}"` 引用入口。多个 Suite 可声明同一依赖，共用本机设置。每个包都要声明自己用到的 `features` 依赖，不能把同一配置键归给其他依赖。

新建 Task 写入 `meta-data/tasks.json`。包内 `tasks.json` 与根文件统一分组，编辑和删除只改来源文件。运行时选择的 Suite 不决定存放位置。ID 重复或文件损坏时，按 **Config** 的路径和位置修复，重新读取 Task 即可。

删除 Suite 前核对预览。取消不会改文件。确认会移除包内 Task、声明和受管定义，保留包外引用者、本机配置与历史。包外引用失效后需改选 Suite 或恢复包。

在本机进入 **Config → 检查依赖**，确认第三方程序和参数后再执行。检查结果不代表功能已经实际调用成功。服务不会安装或修复程序。指定非默认程序的方法见安装目录中的 `setup.md`。

## 自定义终端宿主

在 `agent-host/` 新建 `my-host.mts`。只需定义 `launch.command`，不必修改 `lib/`。以下示例让 Windows Terminal 在指定目录打开新标签页：

```ts
import { defineAgentHost } from '../lib/agent-host-sdk.mjs';

export default defineAgentHost({
    launch: {
        command: ({ cwd, title, harness }) => ['wt.exe', 'new-tab', '-d', cwd, '--title', title, harness.command],
    },
});
```

命令数组的第一项是可执行文件，后面每项是一个参数。不要拼接 shell 字符串。把 `harness.command` 放在终端接受程序和参数的位置。SDK 在目标终端内启动 Pi 或 OMP，透传参数及环境，并独立取得进程信息。终端须能在本机按指定目录运行该命令。需要独立系统终端时，参考 `agent-host/direct/seams.mts`，返回 `{ argv: harness.executable, options: { terminal: true } }`。后端使用请求中的工作目录和环境，追加本次启动参数，不要重复拼接 `harness.args`。独立终端没有控制命令的输出，不调用 `map` 或 `observe`。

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

能直接启动 Pi 或 OMP 的 CLI 可以把 `harness.kind` 和 `harness.args` 分别放在命令的不同位置。这种方式须从可信回执映射实际 Harness 进程的 `pid`，不能用终端 CLI 的 PID 或标签页 ID 代替。类型见 `lib/agent-host-sdk.d.mts`。只加载可信代码，宿主与服务账户权限相同。升级会覆盖三个内置目录和接口清单。

在 `config.toml` 已有的 `[core.agent_host]` 表中修改 `active` 并新增入口，然后重启：

```toml
active = 'my-host'
implementations.my-host.entry = '${core.roots.project}/agent-host/my-host.mts'
```

## 升级并保留数据

原 Orchestrate 入口现为 **Console**。升级前关闭旧页面，同步更新调用方的 `/api/agents/console` 路径、`kind: "console"` 发起结果和错误码。旧接口不再提供。使用原浏览器和地址重新打开页面时，已保存的待重传输入、审批决定和面板偏好会移到新名称下。仅此次更名不需要升级版本 4 数据库。

使用 chief 或 Map 时，请停服备份数据和原有模块，并同时更新 herdr-bot 的 pi-durable 宿主与上文的 `durable-workflow.mjs`。新版只支持原生 Workflow deployment v4。旧版记录仍在历史目录中，但不能查看正文或恢复；请重新发起 chief 或 Map。要查看旧工作流，请在隔离副本中使用配套的旧宿主和旧模块。此限制不影响普通 Agent 和未启用工作流的裸连对话，`herdr-bot.db` 的版本 4 升级独立于 Workflow deployment。

新版不兼容旧声明或旧入口覆盖。新安装包中的根声明和随包 Suite 都已更新。升级包只替换产品文件，不更新现有的 `meta-data/`。**只迁移自己保留的旧文件**，包括从旧安装包留下的 Suite。无需转换即将被替换的产品根声明。

1. 停止服务，备份安装目录和另行配置的数据目录。若改过内置入口，先按上节把改动存到独立文件。不要用安装包覆盖已有目录。若仍有集中式 Suite 清单或普通 Agent 历史 JSON，先在独立副本中用历史版本转换并核对，参见源码提交 `acba8eb` 的 `docs/usage.md`。新版不导入旧历史，也不搬移 Task。
2. **版本 1 的数据库必须先升级到版本 2，即使没有 Console 历史。** 旧工具不再随包交付。使用源码提交 `75dc3d07` 的 `migrate-orchestrate-history`，按该版本的 `docs/usage.md` 在独立副本上先预览，再执行。只有旧 `pi-durable-native` 目录而没有数据库，或版本 2 仍需补导旧历史时，也用该工具。核对导入、重复和无效记录，再用核对过的副本继续升级。保留 `pi-durable-native`，查看正文和恢复仍需要原生数据库。版本 3 和 4 不要运行该工具。

   从新升级包单独解压 `migrate-chat-names.exe`、`migrate-config.exe`、`scripts/migrate-agents.py`、`scripts/migrate-docks.py`、`backend/database/002_to_003_agents.sql` 和 `backend/database/003_to_004_docks.sql`，保留目录结构。

   在安装目录中预览移除旧的命名规则，列出主 Task 文件、每个有 Task 的 Suite 和 Trigger 文件。只传实际存在的文件，可重复指定。核对后在命令末尾加 `--apply`；历史名称不变，不要传入运行数据。

   ```powershell
   .\migrate-chat-names.exe --tasks meta-data/tasks.json --tasks meta-data/suites/scrapling-pi/tasks.json --triggers meta-data/triggers.json
   ```

   如还需升级旧配置与声明，使用 `migrate-config.exe`。在安装目录中用 PowerShell 预览迁移。只列实际存在的旧文件，逐个追加同类参数。`--config` 指定本机或自管配置，`--suite-setup` 指定 Suite 声明，`--json` 指定含旧配置引用的定义。另有自管的根声明时才用 `--root-setup <文件>`。

   ```powershell
   .\migrate-config.exe --config config.toml --suite-setup meta-data/suites/scrapling-pi/setup.toml --json meta-data/suites/scrapling-pi/tasks.json
   ```

   默认只预览。核对归属、路径和引用，解决冲突后在同一命令末尾加 `--apply` 写入。工具把旧声明按依赖重组，把本机 `environment.<依赖键>.path` 转为 `executable` 下的 `type = 'file'` 和 `entry`。Suite 中的 `${environment.…}` 入口引用不改。更早的 `core.node`、`core.chat.pi-durable.node` 若仍存在，按 `setup.md` 核对并合并为一个 Node.js 入口，移除旧键。

   工具仍将 streaming、Dock 父目录、代理和 pi-durable 原生工作流模块移至 `core`，更新对应引用，把 `requires` 改为 `dependencies`。不要把整个 `features` 表改为 `core`。

3. 保持停服。在安装目录中用 Python 3.11 或更高版本预览 Agent 迁移。`--root` 指向安装根目录，不是 `.data` 或数据库文件。即使数据库已是版本 2，也要迁移。

```powershell
python scripts/migrate-agents.py --root .
python scripts/migrate-agents.py --root . --apply
```

脚本不跟随链接，也不处理根目录外的文件。如果本机配置、定义或运行数据在外部目录，先在独立的安装副本下放入这些文件的副本，将副本中的路径指向对应位置。迁移完成后恢复原路径设置，再将转换后的文件放回各自的目录。

核对第一条命令列出的配置、定义、业务记录和数据库。确认目标无误后再执行第二条。脚本在运行数据目录的 `pre-adr0032-<唯一标识>/` 下备份原库和待改文件。脚本转换结构化引用，将版本 2 的数据库升至版本 3，保留已有标识、备忘、历史、委派关联和用户文本。数据库升级失败时事务回滚。服务启动不会自动迁移。

4. 数据库为版本 3 时，保持停服，先运行 `python scripts/migrate-docks.py --root .`。核对清单，解决冲突后再追加 `--apply`。脚本备份到运行数据目录的 `pre-adr0033-<唯一标识>/`，转换配置、定义、脚本、登记和本安装目录中的业务材料，将数据库升至版本 4。其他仓库的内容不改。同步更新旧阅读器书签中的 `readerZone` 为 `readerDock`。
5. 将 `herdr-bot-<版本>-windows-x64-update.zip` 解压到安装目录，覆盖同名产品文件，不删除其他文件。升级包更新程序、主配置、根声明、使用说明、静态页面、运行库和内置宿主。它不含 `config.toml`、`meta-data/`、`.data/` 或自定义宿主。
6. 不要用旧主配置覆盖新版 `herdr-bot.toml`。把必要的定制写入 `config.toml`。如需引入新版 Suite，另解压安装包，逐项比较后合并，避免复制同 ID 的 Task。自定义终端宿主请按[新版接口](#自定义终端宿主)更新，选择程序的字段为 `harness`。
7. 同步更新 pi-pidgin 和接入工具，再重启服务。核对 **Config**、Task、Bot 引用、Dock 和历史。新声明只补缺，不替换已有选择。需要回退时，停服后从备份恢复配套程序、配置、定义及数据。
