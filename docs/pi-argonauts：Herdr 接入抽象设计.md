# Pi-Argonauts：Herdr 接入抽象设计

## 1. 当前范围

**AgentHost（托管方式）**决定如何启动和管理一次 Agent 运行实例。Herdr App 和 Herdr TUI 都能运行 Pi 或 OMP。托管方式不决定 Harness 类型、原生会话身份或 Agent 接入资格。

本次重构只覆盖两个现有宿主。配置、HTTP 回执、历史格式和 pi-durable 自身的运行方式不变。不新增直接 CLI、外部脚本或 PTY 托管。

## 2. 新增托管方式要实现什么

从 [两个 trait](../backend/src/herdr/herdr_host/mod.rs) 和 [共享类型](../backend/src/herdr/herdr_host/types.rs) 开始。对照 [App](../backend/src/herdr/herdr_host/app.rs) 与 [TUI](../backend/src/herdr/herdr_host/tui.rs) 实现。宿主与运行目标均用共享的 trait 对象，异步方法返回 `BoxFuture`。

| 接口 | 实现者必须保证的行为 |
| --- | --- |
| `AgentHost::launch` | 用本次发起参数和启动关联创建目标。取得目标后调用一次 `on_target`，等待进度通知完成，返回同一目标和启动结果。已取得目标后启动被拒绝，仍须保留目标。 |
| `AgentTarget::terminal` | 提供可用的 Herdr 位置和可选别名。没有对应终端时返回 `None`，不把 PID 当作 Pane。 |
| `verify` | 用宿主证据核对本次上报的进程、目录和原生身份。区分目标已结束、归属无法证明、宿主身份错误与上报身份错误。 |
| `submit` | 只向已核验并获准的目标发送一次。授权后不再查询或切换焦点。区分写入前明确拒绝与提交结果未知。 |
| `focus` | 定位指定目标，核对宿主回执，不把命令退出等同于聚焦成功。 |
| `close` | 按宿主规则限制关闭范围，核对回执。关闭失败不撤销业务完成事实。 |

TUI 先创建 Tab，绑定目标后再启动 agent。App 的 `tab.new` 同时请求创建和启动，回执丢失时进程可能已启动。两端都区分未启动、已启动和结果未知。宿主确认启动不等于会话登记成功或输入已就绪。

运行目标持有创建它的客户端。会话切换后可以沿用同一终端，但必须重新核验当前原生会话和接入资格。不能把一次成功核验当成永久授权。

### 接入清单

1. 实现宿主和目标，在 [HerdrClient](../backend/src/herdr/client.rs) 的配置选择处接入。操作不支持时返回 `HerdrError::Unsupported`，不模拟成功。
2. 核对工作位置、状态扩展和展示字段。工作目录与终端位置分开，恢复时可以由宿主选择实际目录。现有 [放置策略](../backend/src/herdr/placement.rs) 和 [状态扩展选择](../backend/src/herdr/native_status/mod.rs) 仍面向 Herdr。无 Workspace 的宿主还需调整发起前的放置和历史展示，不能只注册一个实现就宣称可用。
3. 复用 [Agent 发起和恢复](../backend/src/agents/startup.rs)、[启动关联及输入重试](../backend/src/herdr/launch.rs) 和会话登记。不要在宿主里复制 Task 配置、角色授权、历史保存或重试策略。
4. 按第 5 节验证。新增宿主不应要求消息投递、会话登记或节点完成逻辑按宿主类型分支。

## 3. 后续方案：外部脚本与内部 trait

TypeScript 脚本实现进程间协议，不直接实现 Rust trait。多个脚本可以共用一个 Rust 桥接实现，由可信配置选择脚本。当前未提供该桥接。

只改变程序、参数或工作目录时，脚本可以返回启动计划，Rust 校验并执行。若外部宿主实际发起进程，桥接实现需要取得能操作同一运行目标的引用。无论哪种方式，登记、授权和重试仍由 Rust 公共流程负责。

## 4. 外部接入的最小契约

* 传输：宿主通过 `stdin` 发送一个带版本的 JSON 请求；`stdout` 只返回协议结果，`stderr` 留给日志。Bridge 校验版本、字段、退出状态、超时和结果大小，并把错误转成明确的接入错误。  
* 计划模式：输入只给生成计划所需字段；输出示例为 { version: 1, kind: "command", program: "pi", args: \[\], cwd: "…" }。字段名仅用于讨论，不是已冻结的 ABI。参数用数组，不拼成 shell 命令。  
* 确认语义：脚本返回计划不代表 agent 已启动；外部宿主已启动但回执丢失时，视为结果未知，先按同一次请求或运行引用查证，不直接再发起一次。  
* 运行与信任：参考实现用 TS。已有动态 TS 部署可以复用 Bun；已有 pi-durable 的部署可复用[配置的 Node](https://github.com/hugosol/pi-argonauts/blob/996b446c352a83f460047f3e9d17ef8048237c54/README.md#L28-L47)，选择[兼容的 TS](https://nodejs.org/api/typescript.html#type-stripping) 或构建后的 .mjs。脚本应从服务主机的可信配置注册。子进程不是沙箱，不向脚本传递它不需要的认证材料。

## 5. 验收

现有 App 和 TUI 先用 `agent_launch`、`agent_resume` 及各宿主恢复测试核对启动阶段、登记、输入重试和定位。特别检查 TUI 已建 Tab 但启动被拒绝、App 已启动但后续观察失败、目标替换后停止重试、回执丢失后不重复创建或提交。用受控 CLI 验证协议，不把夹具结果当作已安装宿主的验收。真实双端发起和跨端恢复见[测试指引](agents/testing.md)。

后续增加脚本时，验证计划超时或 JSON 无效不会启动 agent，同一二进制可以按配置选择实现。对真正发起的宿主，另验已启动但回执丢失不会重复发起。逐项说明终端接管、浏览器重连、后端重启恢复和关机联动的支持范围。

通过标准：上层不新增按接入类型分支，原有行为不退化，第三种接入不用改调度代码。如果第三种路径被迫伪造 Herdr 句柄，或只能靠扩大 trait 才能保留行为，先回到使用点重画边界，不急着发布 SDK。
