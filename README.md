# herdr-bot

Windows 上的 agent 对话主界面，本机浏览器与局域网设备访问同一个服务。

## 主要功能

- **Orchestrate** 是默认首页，可查看和操作独立 Chat、历史与会话树，目前由 pi-durable harness 承载。
- **chat** 查看当前与历史会话，恢复原生对话，或监听会话完成后关机。
- **task** 管理发起 Chat 的可复用预设。**suite** 管理 Pi 或 OMP 的[场景工具集](meta-data/docs/usage.md#suite-管理与权威定义)。每个 Suite 都可以单独复制和分享。
- **zone** 登记服务主机的目录，浏览文件、审查 Git 变更，并在该目录发起 Chat。
- **bot** 管理共享能力。**scheduler** 编辑 Map 与 node，校验定义并发起 Run。**workflow** 查看 Run 状态、批准和报告，或恢复关联的 Chat。
- **trigger** 与 Orchestrate、chat、zone 同属工作组，查看自动触发规则，编辑触发条件和主动作。chief 与 Map manager 使用 pi-durable。
- **config** 按 TOML 文件只读查看配置键和值，位于配置组。
- **server** 调用预先配置的启动或停止脚本，也可安排手动关机。

## 构建与运行

构建需要支持 Rust 2024 edition 的工具链、Node.js（含 npm）及 [前端 `packageManager` 指定的 Bun 1.4.4](frontend/package.json)。项目没有声明经验证的最低 Rust 或 Node.js 版本。Herdr 托管 Chat 另需已运行的 Herdr 和已安装的目标 agent。运行[动态 TypeScript 脚本](meta-data/docs/usage.md#动态-typescript-脚本)要求后端的 `PATH` 中有 Bun，服务不会打包或安装它。

在仓库根构建：

```bat
bun install --cwd=frontend --frozen-lockfile
npm --prefix frontend run build
cargo build --release --manifest-path backend\Cargo.toml
```

使用 Windows 上的 pi-durable 时，在构建机用 Node.js **24.18.0** 从仓库根执行：

```bat
npm --prefix pi-durable ci --engine-strict
npm --prefix pi-durable run build
```

开发和部署都只运行项目根下的 `pi-durable/dist/cli.mjs`。部署时将这一个文件放在相同的相对路径，运行机需要 Node.js **24.18.0**，不需要为 pi-durable 安装 npm 依赖。修改 CLI 或构建脚本后重新执行 `run build`；依赖变更后先重新执行 `ci`。输入未变时可一直复用产物。后端不检查源码时间戳，也不会自动构建或回退到源码。缺少产物不影响后端启动，使用 pi-durable 时会报错。

配置 `[core.chat.pi-durable]` 的 `node`、`auth_file`、`data_directory`。使用原生 chief 或 Map 时，另配 `native_workflow = { module = ... }`。完整示例见 [配置样例](config.example.toml)。模型使用 `provider/model`；自定义 provider 沿用 Pi，在所选认证文件同目录的 `models.json` 配置。裸连运行不需要 herdr-app 或 connect-bot，不适用于 chief 或 workflow。此运行路径仅支持 Windows；Linux 尚未适配或验收。见 [平台支持与工具权限](docs/usage.md#orchestrate-平台支持与工具权限)。

pi-durable 复用 `[features.server].proxy`（例如 `http://127.0.0.1:10808`）。配置后，所有 provider 的模型 HTTP(S)、WebSocket 和 OAuth 刷新请求统一经由该代理；不沿用 `NO_PROXY` 绕过项，代理失败不会回退直连。此宿主不支持 SOCKS 代理，配置不兼容会明确拒绝启动。未配置时不启用这项统一代理策略。代理只在 pi-durable 子进程内设置；`bash` 启动的程序继承代理环境变量，但是否遵守由程序决定，不构成网络隔离。修改代理后需重启后端，并重新发起或 Resume Chat；不会自动重发失败输入。

### pi-durable 版本基线与升级

当前集成基线：**Node.js 24.18.0、pi-durable 1.10.0**。配套的 `@earendil-works/pi-ai`、`@earendil-works/pi-coding-agent` 和 `@earendil-works/chord` 均固定为 **1.10.0**。这些是本项目的依赖基线，不表示上游 API 已稳定，也不替代真实模型的人工兼容性验收。

上游源码基线：[`earendil-works/pi`](https://github.com/earendil-works/pi)，Tag `v1.10.0`，完整 commit **`23b38e60d3506a7fefc2b31db65e680f4d7a8350`**；pi-durable 源码位于该提交的 [`packages/durable`](https://github.com/earendil-works/pi/tree/23b38e60d3506a7fefc2b31db65e680f4d7a8350/packages/durable)。源码追溯以此 SHA 为准，不以可能移动的标签或最新分支替代；升级时同步更新版本、Tag 和 commit 基线。

仅支持当前锁定 SDK 的 SQLite 数据格式。旧格式数据库不能读取或 Resume，服务不自动迁移。升级前备份会话数据库。

`GPT-6.3-Astra` 可用于 OMP、Pi 和 pi-durable。OMP 选项为 `low / medium / high / xhigh / max`；Pi 1.10.0 和 pi-durable 提供 `minimal / low / medium / high / xhigh / max`。旧版 Pi 若未收录该模型，需先升级。模型清单更新不改变现有 Task 的默认选择。OMP 19.5.1 的内置目录尚未收录 6.3，部署端须确认原生目录已提供该模型；此版本也不接受 `persistent`，因此不展示该级别。

版本权威来源为 [`pi-durable/package.json`](pi-durable/package.json) 中的精确版本及 [`pi-durable/package-lock.json`](pi-durable/package-lock.json) 中的完整依赖锁定。构建时用 `npm --prefix pi-durable ci --engine-strict` 安装锁定依赖，不要使用 `latest`、`^`、`~` 或通过 `npm update` 顺带升级此宿主。

升级须作为独立、显式的兼容性变更：先审查上游 API 与存储格式变化，同步更新包清单、锁文件及本节基线，再通过受影响的发起、认证、工具、中止、持久恢复和重连定向验收。未经验证，不将新版作为部署基线；涉及真实认证或模型兼容性的检查仍需授权并明确记录结果。

可在产品控制台按 Ctrl+C 或 Ctrl+Break 正常退出后端；该操作不是退出单个 Chat。

裸连的最小交互使用 `POST /api/chats/orchestrate`（`zoneId`、`name`、`model`，可选 `thinking`）；只有原生对话与元数据均就绪才返回 `201`。`GET /api/chats/orchestrate` 列出活动实例；`GET /api/chats/orchestrate/{chatId}` 和同一路径下的 `/events` 读取当前视图，`GET /api/chats/orchestrate/history/{chatId}` 只读持久正文。`POST /api/chats/orchestrate/{chatId}/input` 携带 `runId`、`requestId`、`text`；`202` 只表示 SQLite 已接纳输入，模型是否回答以观察结果为准。回执未知时只能按原请求标识和原文重传，不为同次提交生成新标识。

每个 worktree 单独执行冻结安装。Bun 共享依赖缓存，不共享构建产物；如设置 `BUN_INSTALL_CACHE_DIR`，各 worktree 使用同一目录。清空共享缓存会使引用它的安装失效。更新依赖用 Bun，并提交 `frontend/package.json` 与 `frontend/bun.lock`；测试用 npm 脚本，保留网络护栏。

首次运行前，将 [`config.example.toml`](config.example.toml) 复制为仓库根的 `config.local.toml`，按本机填写根目录、监听地址及 [Herdr 宿主与默认容器](docs/usage.md#选择-herdr-宿主)，不要覆盖已有配置。服务不会回退到样例文件。[提示词直接引用配置键](meta-data/docs/usage.md#提示词配置引用)，不再维护独立词典。旧部署先按[配置迁移说明](docs/usage.md#本机根目录与解析规则)迁移。

仍使用 `suites.json` 的部署须先停服，按[从集中清单迁移 Suite 包](docs/usage.md#从集中清单迁移-suite-包)执行一次离线转换。新版本不自动迁移 Suite。已使用 `meta-data/suites/<id>/suite.json` 的部署跳过此步。

已有部署先读[从旧定义布局升级](docs/usage.md#从旧定义布局升级)，并分清[定义数据与运行数据](meta-data/docs/usage.md#定义数据与运行数据)的存放位置。修改[本机根目录或服务路径](meta-data/docs/usage.md#本机根目录与解析规则)后重启。

从仓库根的控制台启动，让固定操作脚本继承控制台：

```bat
backend\target\release\herdr-bot.exe --config herdr-bot.toml
```

本机访问 `http://127.0.0.1:<端口>/`。局域网设备使用启动日志中的 `http://herdr-bot.local:<端口>/`，无法解析时改用服务主机的局域网 IPv4。手机上的 `127.0.0.1` 指向手机自身。

## 安全边界

**没有账号或身份验证，只应在可信局域网使用，不要暴露到公网。**
能访问服务的设备可以管理 Task、启动 agent、执行配置脚本、操作 Git 和关闭整台 Windows 电脑。
connect-bot 会话写入另有限制：只接受同机来源，见 [ADR 0004](docs/adr/0004-session-write-boundary-same-host.md)。
页面确认不是服务端认证。

## 文档

跨流程共享的执行资料位于 `meta-data/docs/`；流程专属材料位于 `meta-data/workflow-maps/<map>/`。开发、部署与验收资料保留在 `docs/`，通过链接引用同一份运行契约。

- [使用与部署说明](docs/usage.md)：页面导航、server 操作、本机部署与历史迁移。
- [前端四类视图改造与收尾清单](docs/frontend-ui-review.md)：设计约定、已完成的改造、待修复问题与验收条件。
- [Task、Suite 与 Chat 参考](meta-data/docs/usage.md)：执行配置、公开接口、委派与会话恢复。
- [提示词信息归属与 DRY](meta-data/docs/prompt-information-ownership.md)和[共同业务材料契约](meta-data/docs/business-materials.md)：跨流程共享的执行规范。
- [scheduler 使用与参考](meta-data/docs/scheduler.md)：目录配置、定义管理、JSON 格式、接口和问题排查；[页面与开发参考](docs/scheduler.md)保留界面、迁移与验证说明。
- [Map Run 长期需求与契约](docs/workflow-contract.md)：职责、全部承诺、状态规则、接口/记录索引、重要取舍、排除项与 Agent/人工验收边界；无需临时设计材料。
- [scheduler 样例与体验指引](docs/example/README.md)：可复制样例、隔离运行与人工验收。
- [workflow 运行与故障处理](meta-data/docs/workflow-runtime.md#故障处理速查先看现场再向管理者表达意图)：查看失败、Resume、核实/修复与向管理者表达恢复、重试或人工交接意图。
- [领域术语](GLOSSARY.md)与[架构决策](docs/adr)。
- [测试指引](docs/agents/testing.md)：验证入口、夹具隔离与手动网络验收。

## 源码归属

| 功能 | `frontend/src/` | `backend/src/` |
| --- | --- | --- |
| HTTP | `controllers/` 发出请求 | `controllers/` 接收请求，业务模块持有领域规则 |
| Chat、Task、Suite 与 zone | `chats/`、`tasks/`、`suites/`、`zones/` | 同名模块；Herdr 集成在 `herdr/` |
| Orchestrate 页面与交互 | `chats/OrchestrateChatWorkspace.tsx`、`chats/OrchestrateChatHistory.tsx` | 页面 API 当前由 `pi_durable.rs` 中的 pi-durable harness 实现 |
| 会话登记与关机 | `sessions/`、`server/shutdown/` | `sessions/`、`operations.rs`、`shutdown/` |
| Bot、Map 与 Run | `scheduler/`、`workflow/` | `scheduler/` 管理定义，`runs/` 管理执行与脚本协调 |

文件协调及部分生效边界见 [ADR 0016](docs/adr/0016-unified-file-persistence.md)。Chat 发起和恢复的原生身份信任边界见 [ADR 0014](docs/adr/0014-unpersisted-omp-startup-identity.md)。
