# herdr-bot

**在浏览器里给 Windows 主机上的编程助手分配工作、查看 Git 变更，再从电脑或手机接着对话。**

[构建与运行](#构建与运行) · [第一次对话](#第一次对话) · [页面导航](#页面导航) · [升级已有部署](#升级已有部署) · [开发与文档](#开发与文档)

例如，想在提交前检查改动：在 **zone** 登记仓库目录，打开 **Orchestrate → 对话 → 发起 Chat**，选中该目录和一个普通的 `pi-durable` Task，发送：

> 请检查当前仓库中尚未提交的改动。按风险从高到低列出问题，注明文件和行号。只做审查，不修改文件。

在 **zone** 对照文件差异，在 **Orchestrate → 历史** 点 **Resume** 继续追问。两台设备访问的是同一个服务，文件和命令都在 Windows 主机上处理。

> **先限制访问范围。** 页面没有登录验证。能访问服务的设备可以启动 agent、执行预设脚本、操作 Git，甚至关闭整台电脑。zone 只是工作目录，不是沙箱。首次运行建议只监听本机；需要手机访问时才开放给可信局域网，切勿暴露到公网。[会话写入的同机限制](docs/adr/0004-session-write-boundary-same-host.md)不保护其他页面操作。

## 构建与运行

以下命令适用于 Windows PowerShell，从源码构建。已有部署请先看[升级说明](#升级已有部署)。

| 你想做什么 | 入口 | 额外准备 |
| --- | --- | --- |
| 直接在浏览器里对话、查看工具调用、恢复历史 | **Orchestrate**（默认首页） | 构建 pi-durable，准备 Pi 认证文件。普通对话不依赖 Herdr 或 connect-bot |
| 在 Herdr 中启动 Pi 或 OMP，使用已有工具集 | **task** 或 **zone** 发起，**chat** 查看和恢复 | 安装目标 agent，配置 connect-bot，启动 [Herdr TUI 或 App/core](docs/usage.md#选择-herdr-宿主) |
| 让 chief 分派工作，或运行多节点 Map | **chief bot** 或 **scheduler** | 在 pi-durable 基础上部署 [pi-pidgin 原生工作流模块](docs/usage.md#orchestrate-中的-chief-与-map-编排)；Pi／OMP 节点仍需对应宿主 |

### 1. 获取源码和构建工具

需要 Git、支持 [Rust 2024 edition](backend/Cargo.toml) 的工具链、带 npm 的 Node.js 和 [Bun 1.4.4](frontend/package.json)。使用 Orchestrate 时，构建机与运行机都要用 [Node.js 24.18.0](pi-durable/package.json)，这是精确版本要求。

```powershell
git clone https://github.com/hugosol/herdr-bot.git
cd herdr-bot
node --version
bun --version
```

已有源码可跳过克隆。以下命令都在仓库根目录执行。

### 2. 构建页面、后端和对话宿主

```powershell
bun install --cwd=frontend --frozen-lockfile
npm --prefix frontend run build
cargo build --release --manifest-path backend/Cargo.toml --bin herdr-bot
```

前端构建到 `backend/static/`，由 Rust 后端提供页面。使用 Orchestrate 再执行：

```powershell
npm --prefix pi-durable ci --engine-strict
npm --prefix pi-durable run build
```

后端只运行 `pi-durable/dist/cli.mjs`，不会自动构建或回退到源码。缺少它时后端仍能启动，但无法使用 pi-durable。分机部署时，pi-durable 只需复制这个文件并保留相对路径，无需复制 `node_modules`。运行[动态 TypeScript 脚本](meta-data/docs/usage.md#动态-typescript-脚本)则还需让后端能在 `PATH` 中找到 Bun。

### 3. 配置本机

```powershell
if (!(Test-Path .\config.local.toml)) { Copy-Item .\config.example.toml .\config.local.toml }
notepad .\config.local.toml
```

[共享配置](herdr-bot.toml)会加载 `config.local.toml`，不会回退到[样例](config.example.toml)。保存前检查以下几项：

1. **监听地址**：样例的 `0.0.0.0:18787` 会监听所有 IPv4 接口。仅本机使用时，将 `[core.server]` 下的 `listen_addr` 改为 `'127.0.0.1:18787'`。
2. **本机路径**：按[根目录与解析规则](docs/usage.md#本机根目录与解析规则)替换示例路径，尤其是 `zone_parent`、toolkit、agent 目录和固定脚本目录。默认 `meta-data/` 保存可共享定义，`.data/` 保存本机登记和运行历史。
3. **Orchestrate**：取消 `[core.chat.pi-durable]` 及 `node`、`auth_file`、`data_directory` 三行的注释。`auth_file` 指向已有的 Pi `auth.json`，不要把密钥写进 TOML。自定义模型的 `models.json` 放在认证文件旁，模型标识采用 `provider/model`。[认证与刷新规则](meta-data/docs/usage.md#pi-durable-的本机认证)
4. **按需启用编排**：只有原生 chief 或 Map 需要配置 `native_workflow.module`。普通对话保留该行注释即可。使用 Herdr 时，另核对 `[core.herdr]` 的 `backend` 和默认容器名。

### 4. 启动服务

```powershell
.\backend\target\release\herdr-bot.exe --config .\herdr-bot.toml
```

保持控制台打开，访问 `http://127.0.0.1:18787/`。看到 **Orchestrate → 对话** 表示页面已加载；模型是否可用要看实际回复。改过端口时以启动日志为准。

允许局域网访问后，手机使用日志中的 `http://herdr-bot.local:18787/`。名称无法解析时换成主机的局域网 IPv4 地址，手机上的 `127.0.0.1` 指向手机自己。

修改服务或本机 TOML 后需重启后端。控制台的 **Ctrl+C** 或 **Ctrl+Break** 会退出整个后端，不是停止单个 Chat。

## 第一次对话

1. 打开 **zone → 登记已有目录**，为主机上的项目目录指定一个稳定 ID。取消登记不会删除文件。
2. 打开 **Orchestrate → 对话 → 发起 Chat**，选中该 zone 和一个普通 `pi-durable` Task。没有可选项时，到 **task** 创建普通 Task，明确选择有权限使用的模型和思考级别，不选 Suite 或初始 Skill。
3. 核对固定指示和名称预览，填入问题，点 **创建**。如果只想打开会话，取消勾选 **发送初始指示**，点 **仅启动**。进入对话后，按 **Enter** 换行，**Ctrl+Enter** 发送。
4. **中止**只停止当前轮次；**释放会话**结束运行并保留历史。要延续原文，用 **历史 → Resume**；**Rerun** 会新建独立 Chat。

输入已接纳不代表模型已回答。提交结果未知时，用 **按同一请求重传**，不要把同一条消息作为新请求再发一遍。更多操作见[会话树、审批与工具权限](docs/usage.md#orchestrate-平台支持与工具权限)。

## 页面导航

紧凑布局下，在顶部导航条左滑进入配置组，右滑返回工作组。也可以点左上角按钮查看全部入口。[桌面与手机导航](docs/usage.md#页面导航)

| 入口 | 用途 |
| --- | --- |
| **Orchestrate** / **chat** | 分别查看和恢复 pi-durable 对话、Herdr 托管的 Pi／OMP 会话。后者还可设置会话完成后关机 |
| **zone** | [浏览主机文件、审查 Git 差异、提交和同步](docs/usage.md#zone-目录浏览与管理) |
| **task** / **suite** | 复用[发起设置](meta-data/docs/usage.md#从-zone-或-task-发起-chat)，为 Pi 或 OMP 选择[可单独分享的场景工具集](meta-data/docs/usage.md#suite-管理与权威定义) |
| **bot** / **scheduler** | 管理共享能力，编辑和校验 Map，从指定管理者 Task 发起 Run，在 Orchestrate 查看节点、审批和报告 |
| **trigger** | 设置[启动或定时规则](meta-data/docs/usage.md#trigger-页面)，调用 Bot 或向指定 Chat 发送消息 |
| **config** / **server** | [只读查看各 TOML 原值](docs/usage.md#config-只读页面)；右上角 **server** 可调用启动或停止脚本、安排关机 |

## 升级已有部署

- **先停服并备份**[定义和运行数据](meta-data/docs/usage.md#定义数据与运行数据)，包括 pi-durable 的 SQLite 数据库。只支持当前锁定 SDK 的存储格式；旧格式不能读取或 Resume，不会自动迁移。
- **旧目录或配置**：按[定义布局升级](docs/usage.md#从旧定义布局升级)和[本机配置迁移](docs/usage.md#本机根目录与解析规则)调整。提示词现在[直接引用配置键](meta-data/docs/usage.md#提示词配置引用)。仍用 `suites.json` 的部署需[离线转换 Suite 包](docs/usage.md#从集中清单迁移-suite-包)；已有 `meta-data/suites/<id>/suite.json` 则跳过。
- **模型选项**：更新[模型目录](meta-data/task-options.toml)不会更改已有 Task 的默认选择。使用 GPT-6.3-Astra 前确认原生目录已收录；OMP 19.5.1 未内置该模型，也不支持 `persistent`。Pi 1.10.0 和 pi-durable 比 OMP 多一个 `minimal` 级别。
- **代理**：pi-durable 复用 `[features.server].proxy`，支持 HTTP 代理，不支持 SOCKS。配置后，模型 HTTP(S)、WebSocket 和 OAuth 刷新请求全部走代理，忽略 `NO_PROXY`，代理失败时不回退到直连。该策略只在 pi-durable 子进程中生效；`bash` 启动的程序可自行决定是否使用继承的代理设置。修改后重启后端并重新发起或 Resume Chat，失败输入不会自动重发。

### pi-durable 版本基线与升级

[包清单](pi-durable/package.json)与[锁文件](pi-durable/package-lock.json)将 pi-durable、pi-ai、pi-coding-agent 和 chord 固定为 **1.10.0**。上游基线为 `earendil-works/pi` 的 `v1.10.0`，源码以 [`packages/durable` 所在提交 `23b38e60d3506a7fefc2b31db65e680f4d7a8350`](https://github.com/earendil-works/pi/tree/23b38e60d3506a7fefc2b31db65e680f4d7a8350/packages/durable) 为准。

升级时单独审查 API 和存储格式，同步更新版本、锁文件、标签和提交基线，不用 `npm update` 顺带升级。部署前验证发起、认证、工具、中止、持久恢复和重连；真实模型兼容性需单独授权验收。

## 开发与文档

每个 worktree 单独执行前端冻结安装。Bun 可共享依赖缓存，不共享构建产物；若设置 `BUN_INSTALL_CACHE_DIR`，各 worktree 使用同一目录，不要清除仍在引用的缓存。用 Bun 更新依赖并一起提交 `frontend/package.json` 和 `frontend/bun.lock`。修改 pi-durable 源码或构建脚本后重新构建，依赖变化时先重新执行 `ci`。

| 工作 | 入口 |
| --- | --- |
| 前端开发 / 打包 | `npm --prefix frontend run dev` 启动 Vite；`npm --prefix frontend run build` 更新后端提供的静态页 |
| 验证 | `npm --prefix frontend test` 保留网络护栏；`node scripts/test-backend.mjs` 运行后端回归；[定向检查与浏览器验收](docs/agents/testing.md) |
| 页面与服务 | [前端交互](frontend/src/) · [后端模块](backend/src/) · [Orchestrate 页面](frontend/src/chats/OrchestrateChatWorkspace.tsx) · [对话接口](backend/src/pi_durable.rs) · [界面设计与验收](docs/frontend-ui-review.md) |
| 工作流 | [可复制样例](docs/example/README.md) · [页面操作](docs/scheduler.md) · [Map 定义](meta-data/docs/scheduler.md) · [运行契约](docs/workflow-contract.md) · [故障处理](meta-data/docs/workflow-runtime.md#故障处理速查先看现场再向管理者表达意图) |
| 共享资料 | [提示词信息归属](meta-data/docs/prompt-information-ownership.md) · [业务材料](meta-data/docs/business-materials.md) · [Task、Suite 与 Chat 参考](meta-data/docs/usage.md) |
| 参与开发 | [协作规则](AGENTS.md) · [领域术语](GLOSSARY.md) · [架构决策](docs/adr/) · [文件写入边界](docs/adr/0016-unified-file-persistence.md) · [原生身份边界](docs/adr/0014-unpersisted-omp-startup-identity.md) |

<details>
<summary>直接调用 Orchestrate HTTP 接口</summary>

以下路径相对于 `/api/chats/orchestrate`。`POST` 到该地址，提交 `zoneId`、`name`、`model` 和可选的 `thinking`，原生对话和元数据均就绪后返回 `201`。

- `GET` 基础地址列出活动实例。`GET /{chatId}` 读取当前视图，`GET /{chatId}/events` 订阅更新，`GET /history/{chatId}` 只读持久正文。
- `POST /{chatId}/input` 提交 `runId`、`requestId`、`text`。`202` 仅表示 SQLite 已接纳输入。若回执未知，重传时保留原请求标识和原文。

</details>
