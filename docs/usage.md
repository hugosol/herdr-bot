# 使用与部署说明

本页保留部署、页面操作、历史迁移与开发验收；执行所需的共享约定见 [Task、Suite 与 Agent 参考](../meta-data/docs/usage.md)。

发布版见[安装、初始化与升级](GETTING-STARTED.md)。从源码构建或生成两个 ZIP 见 [README](../README.cn.md#构建与运行)。显式指定的 `--config` 优先。否则服务先查找 EXE 旁的 `herdr-bot.toml`，仅在文件不存在时查找当前工作目录。从仓库根目录执行 `cargo run --release --manifest-path backend/Cargo.toml --bin herdr-bot` 即可使用这一回退。

源码版与发布版默认只监听 `127.0.0.1:18787`。允许局域网访问后，其他设备可使用服务启动日志中的 `http://herdr-bot.local:<端口>/`。名称无法解析时，使用服务主机的局域网 IPv4 地址。手机上的 `127.0.0.1` 指向手机自身。服务没有身份验证，只在可信局域网使用。

## 升级前检查

先停服，备份安装目录、配置、定义和运行数据。普通 Agent 和 Console 历史目录共用运行数据目录下的 `herdr-bot.db`。启动时缺库会新建版本 4 的空库，不导入旧 JSON，也不自动升级旧库。升级包不会转换旧 Suite 清单、旧配置键或搬移 Task。

**版本 1 数据库必须先升级到版本 2，即使没有 Console 历史。** 只有旧原生目录或版本 2 需要补导时也可执行。此工具已退役。请在源码提交 `75dc3d07` 的根目录运行以下命令，将 `.data` 替换为运行数据目录独立副本的绝对路径。版本 3 和 4 不要执行。发布版见[升级并保留数据](GETTING-STARTED.md#升级并保留数据)。

```powershell
cargo run --locked --manifest-path backend/Cargo.toml --bin migrate-orchestrate-history -- --data .data
cargo run --locked --manifest-path backend/Cargo.toml --bin migrate-orchestrate-history -- --data .data --apply
```

先核对第一条命令的预览，再执行第二条。工具将版本 1 的库备份为同目录的 `herdr-bot.v1.<编号>.db`，升级到版本 2，并从 `pi-durable-native/<旧 ID>/chat.json` 导入历史目录。已有记录和无效格式会跳过。保留旧文件，不搬移原生对话。导入失败时数据库事务回滚，解决报错后可重跑。只有原生目录而没有数据库时，工具可新建库并导入。

先移除旧定义中的命名规则。升级旧定义前，逐个列出主 Task 文件、各 Suite 的 Task 文件以及 Trigger 文件，先预览，再核对并追加 `--apply`。只传实际存在的文件；两类参数均可重复。迁移仅移除 Task 的 `chatName` 和 Trigger 主动作、降级动作发起快照的 `chatNameRule`，不要传入历史文件或数据库。

```powershell
cargo run --locked --manifest-path backend/Cargo.toml --bin migrate-chat-names -- --tasks D:/Bot/meta-data/tasks.json --tasks D:/Bot/meta-data/suites/review/tasks.json --triggers D:/Bot/meta-data/triggers.json
```

新版只读取[按依赖组织的声明](adr/0030-unified-dependency-declarations.md)。仓库和新安装包中的根声明及随包 Suite 已更新。**只离线迁移自己保留的旧文件**，包括既有部署中继续使用的 Suite。不要用旧根声明覆盖新文件。没有旧文件可跳过这一步。

在新版源码根目录运行以下命令预览。示例假定自定义部署放在 `D:/Bot`。按实际文件增删参数，每种都可重复。`--config` 用于本机配置或自管的主配置，`--root-setup` 仅用于自管的根声明，`--suite-setup` 用于各包声明，`--json` 用于含旧配置引用的定义。

```powershell
cargo run --locked --manifest-path backend/Cargo.toml --bin migrate-config -- --config D:/Bot/config.toml --root-setup D:/Bot/setup.toml --suite-setup D:/Bot/meta-data/suites/review/setup.toml --json D:/Bot/meta-data/suites/review/tasks.json
```

默认只预览。核对每个键的归属、引用和本机值，有冲突先解决，再在同一命令末尾追加 `--apply` 写入。工具转换旧声明和本机 `environment.<依赖键>.path`，仍支持[四项内置配置及其引用](adr/0029-capability-scope-and-startup-requirements.md#一次性迁移配置键)和旧 `requires` 的迁移。Suite JSON 的 `${environment.…}` 入口引用保持不变。更早的 `core.node`、`core.chat.pi-durable.node` 若仍存在，先核对要保留的程序，按[手动指定程序](../setup.md#手动指定程序)合并为一个入口，移除旧键。

如果还在使用旧的集中式 Suite 清单或历史 JSON，先在独立副本中使用包含转换工具的历史版本（源码提交 `acba8eb`），按该版本的说明完成转换并核对数据。不要先用新版写入历史。已使用当前格式的部署不需要这一步。

完成上述旧格式转换后，保持停服。用 Python 3.11 或更高版本在新版源码根目录运行以下命令。将 `D:/Bot` 换成安装根目录，不要指向 `.data`。

```powershell
python scripts/migrate-agents.py --root D:/Bot
python scripts/migrate-agents.py --root D:/Bot --apply
```

脚本不跟随链接，也不处理根目录外的文件。如果本机配置、定义或运行数据在外部目录，先在独立的安装副本下放入这些文件的副本，将副本中的路径指向对应位置。迁移完成后恢复原路径设置，再将转换后的文件放回各自的目录。

核对第一条命令列出的配置、定义、业务记录和数据库。确认目标无误后再执行第二条。脚本在运行数据目录的 `pre-adr0032-<唯一标识>/` 下备份原库和待改文件。脚本转换结构化引用，将版本 2 的数据库升至版本 3，保留已有标识、备忘、历史、委派关联和用户文本。数据库升级失败时事务回滚。服务启动不会自动迁移。

### 从版本 3 升级到版本 4

已是版本 3 的安装直接从这一步开始。保持停服，先预览，再核对并执行。服务启动不自动升级。

```powershell
python scripts/migrate-docks.py --root D:/Bot
python scripts/migrate-docks.py --root D:/Bot --apply
```

脚本在运行数据目录的 `pre-adr0033-<唯一标识>/` 中备份数据库和待改文件。登记列表改为 `docks.json`，本机配置改用 `core.roots.dock_parent`。脚本同步转换定义、`meta-data/scripts/` 下的脚本、运行记录和安装目录内的 `.manager-dock/` 材料。其他仓库不在迁移范围。遇到同名目标或无法判定的引用时，解决列出的冲突后重新预览。回退时停服并一起恢复旧程序、配置、定义、材料和数据。

同步更新 pi-pidgin 和验收工具。旧 `/api/zones` 接口及旧字段不再可用，阅读器书签要将 `readerZone` 改为 `readerDock`。

## Console 平台支持与工具权限

在 **Console** 入口通过 **对话** 和 **历史** 子 tab 切换。该入口目前由 pi-durable harness 承载；页面功能与 harness 类型是不同概念。历史列表展示 `agentId`、名称、状态、`dockId` 和 `conversationId`；点击名称查看正文，点击 **Resume** 返回对话。普通 pi 和 OMP 的历史仍在 **agent** 入口。

**Console** 历史只搜索名称，不匹配 Dock ID 或 Agent ID。先搜索完整目录，再按首次收录时间倒序展示，每页 50 条。**agent** 历史在所有分组和未分组会话中搜索 Agent 名称、原生会话名称、发起名称及已保存的备忘，不搜索 ID。按字面包含匹配，忽略首尾空白与 ASCII 字母大小写。任一成员匹配就显示完整分组，按首次收录时间倒序，每页 50 条。改变搜索条件返回第一页，翻页保留关键词；操作前请先保存备忘，切换搜索或翻页会丢弃草稿。多页列表在顶部和末尾都可翻页，翻页后回到列表开头。

普通对话没有编排区域。有委派时，打开 **会话树** 可以在根会话和各层 Map 管理会话之间切换。树保留 chief 直接委派的独立 Task，但它们不能切换正文。子 Map 管理会话优先显示父流程中的节点标题，根会话保留原名。选中管理会话后，旁边只显示本次 Map 调用的节点、状态和输出。节点使用本次调用时的标题，没有标题时显示节点 ID，同名节点额外显示 ID。展开节点可直接查看完整名称、执行类型、批准、收集、报告、输出和技术信息。只含根管理会话时，直接打开 **执行详情**。收起区域不会切换会话或停止执行。

桌面端首次打开时，编排区随内容增高，最多占会话区高度的 35%。拖动下方分隔线，或聚焦分隔线后按上下方向键，可调整高度。浏览器会分别记住手动高度和开合状态。窗口变矮时，编排区会缩小，为消息和输入框留出空间。

手机端进入会话时，底部抽屉默认关闭。点击 **会话树** 时，普通根会话先显示导航树，管理会话直接显示执行详情。选择树中的管理会话会同时切换对话和详情。点击 **返回会话树** 只改变抽屉内容，不切换对话。选择普通根会话会关闭抽屉。点击顶部把手可在半屏和接近全屏之间切换，也可上滑把手放大、下滑关闭。再次进入只记住高度档位。

点击节点旁的 **子 Map ↗** 进入对应的管理会话。点击 **返回父 Manager** 回到上一级，点击树中的根会话回到根正文。目标会话尚未建立时不能跳转。

切回之前看过的 conversation 时按 conversation id 重新读取最新正文，不预取其他分支。在同一页面内，向上阅读的位置、节点展开状态和详情滚动位置会保留；原本跟随最新消息的会话仍跟随最新消息。Agent 不是 ready 或已释放时不能切换，沿用现有不可用提示。**中止**和**释放会话**仍按整个 run 工作，不因选中子边而改变目标。

页面刷新或 SSE 重连时，运行实例仍存活则恢复当前 focused conversation 的选中和正文；后端重启或 Resume 后从 Agent 自己的 conversation 开始，不保留旧 focus。重复选择同一 conversation 不会重新建立 watch 或重置正文；切换确认前输入区禁用，切换失败保留原正文和选中并显示错误，旧 conversation 的迟到帧不会进入新正文。

输入区跟随选中的 conversation：草稿、待重传内容和接纳回执按 conversation 保存，向子 Map manager 发送不会改变根 conversation 的正文或输入目标。Agent 不是 ready 或已释放时输入区不可用，沿用现有不可用提示。

会话树优先显示生成中、工具中、等待中、运行后、空闲或失败。空闲不表示 Map 调用结束。调用结束或取消后显示终态。生成中和工具中使用流动动画；等待中、运行后、空闲和失败保持静态。系统启用 reduced motion 时全部使用静态文字，不播放流动动画。Map 内的 Task、脚本和结束节点只在执行详情中显示。

标题栏的 **失败** 数量统计当前编排运行中仍失败的节点，包括嵌套 Map。分支数字包含其子分支，不重复计入总数。点击数量可展开会话树并定位第一个失败的 Manager；会话不可用时只高亮对应分支。后台失败不会切换对话或打开已收起的区域。每次执行尝试首次失败时，节点详情自动展开一次。手动收起后，重复更新不会再打开它。重试后按新尝试计数。

对话页在 PC 上并排显示会话列表与正文；手机和平板通过 **切换会话** 展开列表。输入区保持在正文下方，Enter 换行，Ctrl／⌘ + Enter 发送；切换 Agent 保留各自草稿。向上阅读时不自动跟随新回复，点击 **回到最新** 恢复跟随。助手回复支持 Markdown。用户和助手消息按浏览器本地时间显示，非当天加日期，跨年加年份。助手时间是请求开始时间，缺少时间的旧消息不补写时间。对话和历史正文默认隐藏工具调用，点击 **显示工具详情** 可按原顺序查看所有工具的单行摘要（包括未知工具），展开摘要查看参数、结果或错误。点击 **隐藏工具详情** 返回纯对话，切换会话后恢复默认隐藏。审批和运行异常不受此开关影响。参数和结果各最多显示 8,000 字符，错误最多显示 2,000 字符，截断处有提示。详情最高 320px，内部滚动；原始持久记录不截断。工具结束不等于业务完成。

显示工具详情时，脚本型 Bot 的工具调用下方显示**脚本输出预览**。展开 Map 执行详情中的脚本节点，也能看到当前执行尝试的预览。重新执行后，旧工具记录仍保留原尝试的输出。预览合并标准输出与标准错误的最近五行，尚未换行的内容也会更新。每次执行独立保留预览，成功、失败或取消后仍可查看；刷新、重连及查看历史会恢复已保存的内容。预览只供用户观察，不进入模型上下文、collect 或成果报告，也不改变成功判定。预览以纯文本展示并过滤终端控制序列，每行最多保留 512 字节，超出显示省略号；不提供完整日志。后端中断后只能恢复已保存的内容，预览不能证明脚本仍在运行。未采集过输出的历史调用显示“无已保存的输出预览”。

**中止**停止当前轮次，**释放会话**结束运行并等待退出确认；释放不删除持久历史。输入已接纳不等于模型已回答；提交结果未知时不自动重发，只能点击 **按同一请求重传**，沿用原请求标识与原文。

pi-durable 裸连 Agent 目前仅支持 Windows；Linux 尚未适配或验收。未来适配建议使用 systemd/cgroup 管理进程树。整个服务位于同一个 cgroup 并不等于能按 Agent 单独隔离和释放：结束整个组也会影响其他 Agent。应为每个 Agent 建立独立的 cgroup 边界，并确认所属后代已退出后再解除占用。Linux 的 `PR_SET_PDEATHSIG` 只向设置过它的直接子进程通知父进程退出，不会自动传递给全部后代，不能替代完整的进程树清理。

工具以服务账户的权限在主机上执行，没有权限沙箱；选择 Dock 只是选择工作目录，不限制可访问的文件、命令或网络。强制结束进程不是副作用回滚：已发生的写入、命令或外部请求不会被撤销，尚未持久化的对话片段可能丢失。不要依赖释放来撤销操作或保证零数据丢失。

裸连不使用 Pi Suite、扩展或 connect-bot，也不获得 chief 或 workflow 的 agent 权限。Direct、App 和 TUI 发起的 Pi 或 OMP 会话都须通过 connect-bot 确认接入。启动了 agent 或找到了原生会话，不代表发起或 Resume 已成功。接入未确认时应先检查所选宿主的终端，系统不会自动重复启动。

### Console 中的 chief 与 Map 编排

普通裸连 Agent 不加载业务角色。要使用原生 chief 或 Map，先在配对的 pi-pidgin 仓库构建模块：

```sh
bun run build:native-workflow -- --outfile C:/owned/native/durable-workflow.mjs
```

构建产物放在部署目录，不要放仓库的 `dist/` 或 `.data/`。pi-durable 与服务使用同一个 Node.js 入口。要更换程序，按[手动指定程序](../setup.md#手动指定程序)设置本机 `environment.core.node.executable`。在本机配置中填写模块路径，然后重启后端。Map 使用已有的 `scheduler.map_directory`。

```toml
[core.agent.pi-durable]
auth_file = 'C:/owned/native/auth.json'

[core.agent.pi-durable.native_workflow]
module = 'C:/owned/native/durable-workflow.mjs'
```

- **chief bot**：创建 `harness=pi-durable`、类型为 chief 的 Task，选择模型与思考级别，不选择 Suite 或初始 Skill。在弹窗中选中该 Task，在请求中指定 Map 的 JSON 文件名，例如 `deliver.json`。已有当前 chief 时，按钮直接打开对应会话。重启后端后，可新建 chief 或从 Console 历史明确 Resume 原 chief。
- **scheduler**：选择 `harness=pi-durable`、类型为 manager 的 Task。确认发起预览后创建独立根 Map，不经过 chief。manager Task 不从普通 Agent 发起窗口直接启动。

每次 Map 调用只加载并冻结自己的定义。根 Map 审批预览与实际委派使用同一份定义；嵌套 Map 到派发时才读取。已经创建的调用恢复时使用冻结定义，不受目录中后续修改影响。尚未创建或以后再次创建的子调用可以使用更新后的定义。不会启动前读取所有子 Map，也不维护另一份配置版本目录。

Map 的 Bot 引用继续选择目标。嵌套 Map 由 pi-durable 原生流程执行，不要求 manager Task 编排。Pi/OMP 节点沿用原有 Task 与 Suite 启动入口；它们需要的 Dock、工作目录、提示与工具配置由原有启动链处理，不复制为 durable 配置系统。节点成果仍须通过原有审批和报告入口交接。原生流程接收这些事实，不以外部 Agent 退出代替节点完成。当前原有 Map 接入使用一个派发名额，支持具名参数、Script Bot 和 end node。真正的 Run 文件输入、`auto_close` 和多派发名额尚未支持或验收，依赖这些能力的配置不能静默按单名额上线。

原生管理者的模型和基础扩展选择仍受存储配置约束。旧格式的工作流历史不能查看或 Resume，不会自动迁移。文件工具及外部执行沿用各自宿主权限，不提供额外沙箱。

原生对话中的审批没有截止时间。点击**关闭**只收起窗口，通过**查看待审核操作**再次打开。Escape 可收起普通审批窗口，但不会关闭 Map 审批表单。拒绝 Map 委派时，先点击 **拒绝本次操作**，可填写反馈，再点击 **确认拒绝**。点击 **返回** 不会提交决定。断网、页面刷新或执行进程重开不创建新审批。结果未知时，**按原决定重试批准／拒绝**只重送原审批 ID 和原决定。浏览器保留的重送信息不是已接受的审批事实。错误运行、失效请求或相反答复不会覆盖原决定。

原生模块只读认证文件，不写入或刷新 OAuth token。凭据失效时先在提供凭据的客户端完成登录。使用服务原有的可信网络边界，不增加审批人权限模块。

选择 Map 管理会话后，在 **执行详情** 中查看本次调用。状态条表示各状态的节点数量占比，不是剩余时间。节点按调用时的定义顺序排列，执行成功不等于已完成交接。展开节点可分别查看批准方式、收集情况、最新报告和输出路径。最终输出列在节点下方。顶层 Map 完成后，原生运行把结果提交给 chief，由 chief 呈现；不会因此自动委派下一项工作。内部子 Map 完成仍须向父节点独立交接。原生入口不支持失败重试、完整取消矩阵或历史迁移。

## 本机根目录与解析规则

源码版和发布版首次启动时都在 `herdr-bot.toml` 旁生成 `config.toml`。打开 **Config**，按[本机填写说明](../setup.md)设置要用的目录后重启。三个目录未填写时仍可正常启动，使用相应能力时再提示缺失的配置键。系统配置 `herdr-bot.toml` 通过顶层 `local_file` 指定本机文件，位置相对服务配置目录。启动时按部署根和各 Suite 包的 `setup.toml` 补缺，不覆盖已填值。隔离部署可以省略 `local_file`，将全部设置放在自己的服务 TOML 中，服务不会将声明写入主文件。

旧源码版如果只需更改文件名，停服备份后将 `config.local.toml` 重命名为 `config.toml`，再启动新版。若两个文件都存在，先核对并合并设置，不要直接覆盖。服务只读取 `local_file` 指定的文件，不自动查找旧名。

两份文件在启动时合并。同名表逐项合并，本机标量和数组覆盖共享值；缺省项使用服务默认值。提示词直接引用同一份已加载配置，例如 `${core.roots.project}`，仅供提示词使用的文字可放在 `[core.values]`。修改这两份文件后均须重启，页面和提示词不会提前使用尚未生效的内容。不要在普通参考值中保存凭据。

- `core.roots.project` 定位项目；`core.roots.meta_data = '${core.roots.project}/meta-data'` 定位定义与共享文档；`core.roots.data = '${core.roots.project}/.data'` 定位运行数据。各根也可独立改为绝对目录，不需要新增配置文件。
- 交付配置中的 Task、Bot、Map、Suite 包及运行说明引用 `core.roots.meta_data`；历史、Dock 登记、Run 和迁移标记引用 `core.roots.data`。运行数据路径由此根目录统一推导。静态页面仍通过 `core.roots.project` 定位。已有部署先做[升级前检查](#升级前检查)。
- Dock 本机绑定、Agent 历史及 Run 中的实际路径仍属于运行数据，不随配置迁移或改写。

`core` 表示 herdr-bot 的内置能力，`features` 表示用户无需修改 herdr-bot 源码就能通过 Suite 添加的扩展能力。Suite 能引用内置能力，不代表它能提供这项能力。不要按 `core` 前缀判断启动必需项。例如 `core.node` 和 `core.hc` 都是核心环境依赖，正常启动需要 Node.js，只有 Herdr App 托管用到 `hc`。

`core.roots` 保存基础目录，`core.server` 保存监听地址，`core.agent_host` 保存宿主设置，`core.agent` 保存固定接入工具与 Harness 数据目录。Suite 资源按 `features.suite.skills`、`mcp`、`lsp`、`dap`、`extensions`、`repositories` 分类，也可自行命名 `features` 分组。清理参考目录位于 `features.cleanup.temp`。

streaming 启停、新建 Dock、代理和 pi-durable 原生编排使用 `core.operations.streaming`、`core.roots.dock_parent`、`core.server.proxy` 和 `core.agent.pi-durable.native_workflow.module`。按[本机填写说明](../setup.md)设置。Suite 直接引用共享代理，不在包内重复声明。

### 随包配置声明

作者按需在 Suite 目录中手建 `setup.toml`，在 `setup.md` 说明安装和填写方法。创建或升级 Suite 不会自动生成声明。根和 Suite 都按完整依赖键组织声明，没有顶层 `config` 或 `environment`。根可定义 `core` 和 `features`，Suite 只能定义 `features`。下面的 Suite 额外需要 Git，使用 Rust Analyzer 和 CodeLLDB：

```toml
dependencies = ["core.git"]

[features.rust-analyzer.executable]
type = "command"
command = "rust-analyzer"
check_params = ["--version"]
expect_pattern = '^rust-analyzer'

[features.codelldb.executable]
type = "file"
entry = "${features.suite.dap.codelldb}/extension/adapter/codelldb.exe"

[features.codelldb.config]
features.suite.dap.codelldb = "/*unset*/"
```

`config` 下用 TOML 点号键或子表写完整配置键，直接赋值。上例只向本机文件补入 `features.suite.dap.codelldb`，填写 VSIX 解压目录即可。引用可以是整个值或带相对后缀的前缀，可以逐级传递，不能循环。`core` 不得依赖 `features`。路径相对提供值的文件解析。只有完整字符串 `"/*unset*/"` 表示未填，空字符串、`false`、`0` 和空数组都是已赋值。

多个包可独立声明同一依赖，不自动加包名前缀。每个配置键只能归属一项依赖，其他依赖可引用它。即使值相同，也不要把同一键声明在不同依赖下。同一依赖的配置按键合并，只补缺键和未填值。值或结构冲突时跳过冲突分支并列出来源，已有本机值不能消除冲突。移除 Suite 不会清理本机配置。

### 环境依赖

每项依赖可只声明配置，也可声明一个 `executable`。`type = "command"` 必须配 `command`，按命令名查找服务的 `PATH`。`type = "file"` 必须配 `entry`，指定文件。两种字段互斥，命令名和文件名不必等于依赖键末段。不同命令分开声明。多个包共用同一依赖时，入口和验证方式必须一致。

在 DAP 的 JSON 中写 `"command": "${environment.features.codelldb}"`，检测和调用都使用[本机选定的入口](../setup.md#手动指定程序)。引用中不追加 `.executable`。普通配置引用只替换值，不采用入口覆盖，也不建立运行依赖。不要在普通配置中引用环境依赖。

每个包自行声明所用的 `features` 依赖。Pi 或 OMP 随宿主自动加入，直接引用 `${environment.core.git}` 时也不必再列 Git。仅 Suite 可在文件开头用顶层 `dependencies` 列出额外的核心依赖。根声明把依赖关系写在具体依赖下，例如 `[core.pi]` 下的 `dependencies = ["core.node"]`。不能循环依赖。

省略 `check_params` 时只查入口，空数组表示无参数执行。有参数时逐项填写，不要拼接 Shell 命令。探测要求退出码为零。若声明 `expect_pattern`，还须有一个输出流去掉首尾空白后匹配正则。无论是否匹配，都会显示两个输出流。超过 5 秒或合计超过 64 KiB 时终止并说明原因。接口中的探测参数字段由 `probe` 改为 `checkParams`。

本机在 Config 点击「检查依赖」才会全量检测。核对第三方程序和参数后确认执行。所有本机页面共享最近一次结果；重启后清空。检查无权替代真实业务验收，也不阻止发起操作。

共享文件中的 `[sessions]`、`[scheduler]`、`[tasks]` 等业务段保持原名，只更新其中的引用，例如 `${core.roots.meta_data}/tasks.json`。Config 页面按原始 TOML 层级显示这些分组。

只读查看根解析结果：`cargo run --quiet --manifest-path backend/Cargo.toml --bin herdr-paths -- --config herdr-bot.toml`。它输出 JSON，不启动服务或创建业务目录。`--paths` 仍用于隔离验收的独立依赖根清单，不是服务的第二套配置源。隔离验收如何指定依赖位置见[测试指引](agents/testing.md)。

### Config 只读页面

在配置组打开 `config`。展开页面底部默认收起的「配置浏览」，选择文件名，一次查看一个文件。所有 TOML 都按对象与数组层级展示 key/value：每个文件的根级普通值排在分组前，对象缩进，数组成员分别分组，非空集合默认展开并可折叠。排序不改变数组成员顺序。带点号等特殊字符的字面键保留引号，不误拆为嵌套字段。覆盖服务 TOML、配置的本机 TOML 和 Task 选项目录 TOML，不列出构建清单或 JSON 业务定义。

下方文件树只显示各文件明确写出的 TOML 值，不合并文件、不补默认值，也不展开 `${core.roots.project}/meta-data` 等根引用。即使本机文件覆盖某个值，切回服务文件仍显示原值。服务文件和本机文件的内容以启动时读取的版本为准，改盘后须重启才会显示新值。Task 选项目录随页面请求重新读取，不需要重启。读取失败时，页面在该文件下显示错误，不显示为空配置。

「依赖清单」只列有 `executable` 的依赖，按 `core` 和 `features` 分组。组内先列「用命令验证」，再列「仅检查入口」，同类按名称升序。名称旁的图标对应底部图例。展开单项可查看入口、参数和探测输出。`features` 额外列出声明来源，`builtin` 表示系统内置声明，其他名称是 Suite ID。

「依赖清单」和配置「声明来源」中的星号表示「启动必需」。只有根声明的 `core` 依赖可以设置 `required`，省略时为 `false`。例如 `[core.pi]` 下的 `required = true` 同时标记 Pi 入口和它的全部关联配置，不传递给 Node.js。默认标记 Pi、Node.js 和 toolkit，不标记 OMP。toolkit 只有配置，只在配置诊断中显示。

星号不会随检测结果变化，不会触发命令或阻止启动。实际阻止正常启动的原因单独列出。「依赖清单」和「声明来源」可以分别「展开全部」或「收起全部」明细，收起明细后仍能浏览各项结果。点击分组名可单独收起整个分支。

「配置诊断 → 声明来源」按配置树列出本次启动的生效值。展开配置项，可对照完整键名、每份 `setup.toml` 的声明值和本机配置文件中的原值。用 `${…}` 引用其他键时，本机一栏保留表达式，生效一栏显示解析结果。多个包声明同一键时只列一次本机值和生效值。本机覆盖、待填、引用失败和声明冲突会分别标注。声明有冲突时，已有的本机值仍可能生效。仅配置模式下不显示业务生效值。敏感值及其解析结果会隐藏。

页面不提供编辑、保存或配置重载。浏览器通过 `GET /api/config/mode` 判断运行模式，通过 `GET /api/config/source` 读取原值和诊断。正常模式下，供 Agent 参考的 `GET /api/config` 返回合并并解析后的有效配置。`${core.values.api_url}` 取自实际绑定的 HTTP 地址和端口。通配地址分别使用 `127.0.0.1` 或 `[::1]`。无需填写该键，旧手填值不会作为后备地址。接口不接受任意文件路径。不要在普通配置值中保存凭据，即使页面会隐藏凭据字段。

Task 来源问题以最近一次读取为准。两个模式都可以在 Config 重新读取根文件和各包的 `tasks.json`。文件损坏时按路径修复；ID 重复时核对每个名称、文件和位置，保留正确的定义。重新读取不会改动本机配置，也不会更新启动时的配置值或诊断。

本机配置文件不可读、TOML 语法损坏、找不到 Node.js 或 Node.js 不具备所需运行能力时，只要页面和监听端口可用，服务就只在本机回环地址开放 Config。此时不读取 Task 选项，不启动业务数据库、AgentHost 或调度，其他操作接口不可用。按页面提示修改文件并重启。主配置无法读取、页面无法定位或端口被占用时，请查看启动错误。

## 定义数据与运行数据

### 从旧定义布局升级

1. 停止旧服务并备份。将服务配置放在原布局的根目录，不让新旧服务同时写入定义。旧源位置总是相对服务配置，不随 `core.roots.data` 迁移。
2. 当配置指向该目录下的新默认位置时，新版本启动会分别复制 `.data/tasks.json`、`.data/bots/` 和 `.data/workflow-maps/`，保留完整内容和旧源。其他运行数据不搬动，显式配置的其他目标不自动导入旧默认数据。
3. 启动先检查所有待迁项目的冲突，再复制。新旧同时存在时，目标必须与旧源完整一致，目录增减文件也算冲突；链接、junction、异常文件类型及 I/O 错误都会阻止启动。保持停服，备份并确定权威版本，让目标与旧源一致或移走冲突目标，再启动。不要盲目覆盖。没有跨文件事务；写入中途失败可能已完整复制部分项目，排除错误后可重启确认，不会覆盖已有内容。
4. 切换成功后在 `core.roots.data` 记录 `.definition-layout-v1-tasks`、`.definition-layout-v1-bots` 和 `.definition-layout-v1-maps`。此后只读写配置的新位置，旧备份不会重新填入已改动或删除的数据。不要删除标记来刷新定义。升级后核对 task、bot 和 scheduler 列表；原生会话与 Run 历史不改写。

## 脚本空白 Bot 创建

真实 Task／Map 的成功与拒绝实例、在途 HTTP 返回和实际文件消费者证据可用[后端隔离回归](agents/testing.md#typescript-空白创建公开-http文件回归)重现。记录型外部宿主只证明协议；不等于真实 manager 会话或页面验收。

## 界面外观

状态不能只靠颜色辨认。节点使用形状区分批准模式，Git 变更提供状态说明，diff 保留 `+` 和 `−` 标记。屏幕阅读器可读取完整标题、操作对象和当前分组。正文与代码使用本机字体，不请求外部字体。系统的“减少动态效果”设置关闭非必要过渡，不延迟操作或状态反馈。

## 页面导航

主界面根据浏览器可用宽度自动选择布局，不区分设备型号。旧链接中的 `layout` 参数不再影响布局。

- **桌面布局（大于 900px）**：左侧常驻导航，同时显示日常工作组 `Console / Agent / Dock / Trigger` 和配置组 `Task / Suite / Bot / Scheduler / Config`。
- **手机布局（不超过 900px）**：顶部横向导航显示当前组。在导航条内左滑打开配置组，右滑回到日常工作组；内容区滑动不切组。点击左上角菜单按钮可展开全部入口，选择入口、点击遮罩或按 Esc 收起。

调整窗口宽度或旋转屏幕不重新加载页面，保留当前入口、编辑内容和筛选状态。同一页面期间切换分组会记住每组上次访问的入口。系统启用“减少动态效果”时，标题栏和导航不播放装饰动画。

首次打开和普通刷新默认进入 **Console → 对话**。要查看普通会话，请选择第二个入口 **agent**。打开 `#agent/history/<编码后的 Agent ID>` 深链时直接进入对应的 Agent 历史（`agent-history`）；带 HTML 阅读位置的链接仍恢复文件和阅读位置。scheduler 发起与角色 Task 前提、三份记录及启动失败处置见[Map Run 运行说明](../meta-data/docs/workflow-runtime.md)。

发起 Agent、新增或编辑 Task、编辑 Trigger 发起配置时，按 Escape 不会关闭弹窗或丢弃输入。要退出，请点击“关闭”或“取消”。

`bot` 是共享 Bot 管理功能的独立入口。Task 列表右侧与 Scheduler 的 Map 明细标题下方显示关联 Bot：唯一关联时点击即切换到 Bot 入口并打开明细；无关联时显示不可点击的“无关联 Bot”，多个关联时显示不可点击的“关联冲突”，不任意选择，也不新增保存限制。Map 此处只查找执行目标为该 Map 的封装 Bot，不列出其节点使用的 Bot。

关联按钮显示目标类型与名称。在 Bot 明细点击目标按钮可打开已保存的 Task 或 Map；未绑定、目标不存在或读取失败时不能跳转。关联跳转会直接丢弃受影响的草稿，不自动保存或弹出离开确认。先保存需要保留的改动。普通离开确认不变，切换导航布局不会离开编辑页。

Task 列表名称、Bot 明细名称和 Scheduler 的 Map 明细标题旁均提供铅笔按钮，可直接修改对应 Task 名称、Bot 名称或 Map 的 `title`。点击后在原位输入，只有按 Enter 才保存去除首尾空白后的名称；输入法选词时的 Enter 不保存。失焦、Escape、切换页面／明细或打开其他编辑／操作弹窗均取消未提交的修改；空名称或与原名相同不发送请求。保存失败会显示错误并退出输入，保留原名称；只有后端成功后才更新显示。Task 原有“编辑”三步流程和 Bot 原有完整编辑入口保留，Scheduler 原“修改显示名称／保存名称”入口移除，统一使用标题旁铅笔。

改名允许重名，不改变稳定 ID、文件名、引用关系或既有 Agent／Run 名称；修改 Map 标题也不修改 Bot 自身名称，Bot 的目标名称从 Map 读取，不另存副本。保存后以服务端返回值更新列表与明细。Map 并发修改造成版本冲突时需重新加载后编辑，不覆盖他人的修改。Bot 与 Scheduler 保留各自的刷新操作。

右上角的 `server` 按钮在同一页面打开独立内容页，不打开新窗口；右上角原按钮变为“返回”，点击后回到进入前的入口并恢复为 `server`，内容区不另设返回按钮。键盘可用 Tab／Shift+Tab 聚焦可见入口，Enter／Space 激活，方向键及 Home／End 在可见入口之间导航。进入 server 后焦点移到返回按钮，返回后恢复到此前入口。紧凑导航切组使用横向滑动及回弹过渡，布局展开／收起保留淡入效果；减少动态效果的系统设置会关闭自动过渡，但保留手指直接拖动反馈。

### Dock 目录浏览与管理

Dock 列表显示目录名、稳定 ID 和服务器完整路径，可按名称、ID 或路径搜索；标题旁的数量为当前匹配数／登记总数。点击目录行进入只读文件浏览，点击“发起 Agent”仍以该行稳定 ID 打开发起窗口。Git 待提交数量使用蓝色纯数字角标，与领先 upstream 的数量分别显示；冲突保留警示色，悬停或辅助技术可读取完整状态，不把未知状态当作零。目录行不再另显示“浏览 →”文字，点击入口保持不变。

“登记已有目录”绑定服务器现有路径；“新建 Dock”仍受服务器创建父目录配置限制。取消登记需要二次确认，弹窗标明目标 ID 与路径；取消或按 Escape 不发送移除请求，确认后仅移除登记，不删除文件。登记与新建弹窗不响应 Escape。点击“取消”关闭后，焦点回到原入口；请求进行中不能关闭。

电脑端文件浏览保留目录树／文件预览分栏，手机端保留目录与内容的单窗切换及返回按钮。进入目录从页首显示，返回列表恢复原滚动位置；搜索条件保持。Commit 和 Sync 会在变更页上方弹出确认框，背景变暗但仍可见。点击“取消”或按 Esc 可返回审查，不会提交或同步，已填写的提交信息会保留。

进入 Git Dock 的“变更”后，默认比较 HEAD 和当前工作树，包含已暂存、未暂存以及未被忽略的未跟踪文件。只有默认比较显示提交信息、Commit、检查远端和 Sync。选择固定提交不会切换分支或改动文件，即使该提交恰好是 HEAD，比较也保持只读。点击“恢复默认”可继续审查待提交变更，已填的提交信息仍在。

先选“目标”查看一次提交相对第一父提交的变化。首次提交与空树比较。再选“源”可直接比较任意两次提交，即使跨分支也不换成共同祖先。重新选择同一目标也会重置源。当前工作树只能作为目标，选择它会恢复默认比较；再选固定提交为源，可只读查看工作树相对该提交的最终差异。

在版本选择器中可按本地分支浏览提交、搜索提交信息或加载更多。输入完整提交 ID 或至少 4 位的唯一短 ID，可跨本地分支查找。比较两次提交时，选择 HEAD 会固定为点击时读到的提交 ID，之后的新提交不会改变比较。目标为当前工作树时，选 HEAD 为源会恢复默认比较。若固定提交已不在任何本地分支的历史中，请重新选择。

“提交记录”显示目标提交的完整说明。比较多次提交时，沿目标的第一父提交链回溯到源，按从旧到新的顺序列出源之后的提交，先显示最近 20 条，可向上加载更早的记录。展开正文可读完整说明，展开合并提交可逐层查看合入提交。没有可列出的比较主线时显示“无法展示提交说明”，仍可查看文件差异。即使文件变化相互抵消，提交记录也会保留。

点击记录主体可连续预览每次提交的文件差异，不改变顶部版本和提交列表。“返回整体比较”恢复原来选中的文件和阅读位置。折叠记录不会退出预览，切换版本会退出预览并保留整体折叠偏好。手机端从文件差异先返回文件列表，再返回整体比较。

“变更（N）”表示当前查看的差异文件数，没有差异时显示 0。更换比较对象会清空所选文件，浏览分支或取消选择不会。切到“文件浏览”再返回会保留比较，文件浏览的内容、着色和 Dock 列表的待提交角标不受影响。重新进入 Dock 或整页刷新后恢复默认比较。

变更视图的文件区默认按树形显示，只包含当前比较的差异文件及其父目录。点击“树形”或“列表”切换显示，不改变变更范围、当前选中文件、diff 或提交行为。目录默认全部展开，目录优先，同层按名称排序；点击目录仅展开或折叠。树形按新路径放置接口已识别的重命名项，并标注旧路径，不自行合并新增与删除。

显示方式与折叠状态只在当前 Dock 页面内保留，切换树形和列表不会清空折叠状态。重新进入 Dock 或整页刷新后恢复默认，不保存浏览器偏好。手机端的文件区也提供切换，文件与 diff 仍采用单窗返回流程。

### 选择 Herdr 宿主

在本机配置的 `[core.agent_host]` 中用 `active` 选择 `app`、`tui` 或 `direct`。发布版的 `agent-host/` 中，`direct/`、`herdr-app/` 和 `herdr-tui/` 分别包含入口 `index.mts` 和实现 `seams.mts`。共用接口见 `agent-host/seams.d.mts`，运行时引用 `lib/agent-host-sdk.mjs`。保留这两个目录的相对位置。源码版沿用仓库的 `agent-host/` 及其 SDK。两种布局都以 `core.roots.project` 为准，未设时以主配置目录为准。

三种方式都需要支持原生 TypeScript 的 Node.js，推荐使用 LTS 版本。运行时低于 `toolchain.node.minimum_version` 会警告并尝试执行，不锁定补丁版本。发布版预选 Direct，未配置托管方式时也默认 Direct。显式选择无效、入口缺失或配置错误都会阻止服务启动。修改选择后重启，新发起和恢复使用新的宿主，不迁移运行中的进程。

**从旧配置升级：** 先停止服务并备份配置。新版主配置已有 `core.agent_host`，优先于旧 `[core.herdr]`。升级前把原宿主、工作区和命令显式写入本机 `core.agent_host`。只有没有任何 `core.agent_host` 的旧布局才会自动转换 `[core.herdr]`，原 `backend = 'app'` 保持 App，原 `tui` 或省略 `backend` 保持 TUI。主文件和本机文件分开配置时，合并后的宿主设置写入含旧段的本机文件。改写会重新排版 TOML 并移除注释，原始字节保存在各文件旁的 `.pre-agent-host` 备份中，请按配置文件同等保护。若备份冲突或写入失败，按启动错误核对原件和备份，勿直接覆盖。再次启动不会从备份重新导入。

App 模式下，`HERDR_APP_HOME` 指向所选窗口。新 Tab 中的启动包装器通过 core 已有的 `HC_TERMINAL_ID`、`HC_TERMINAL_SOCKET` 发布本次终端来源；后端核对创建回执、启动凭据、core 身份及进程归属后，后续 `hc` 调用显式使用该端点，不按后端默认 `HC_SESSION` 猜测实例，也不依赖旧终端的 `herdr.space`、`herdr.tab` 标签。`core_executable` 只选择配套 CLI，不选择目标 core。仅关闭 App 窗口不会退出 core。短终端地址相同、App Tab 回执或启动来源上报都不能单独证明原生会话身份及输入就绪。来源缺失、core 或进程改变时停止操作，不切换到默认 core、不重放创建。App 的聚焦和关闭仍通过现有公开接口执行；外部校验不等于 App 内原子绑定操作，并发重启或移动下无法确认的结果保留为未确认。无需修改或替换 herdr-app、herdr-core。

`workspace_name` 是默认容器名称的唯一来源：TUI 匹配 Workspace label，App 匹配 Space name。发起和恢复时先按工作目录末级名称精确匹配；无法取名或确认没有匹配时才查找唯一默认容器。查询失败、名称歧义或默认容器不可用时不启动。它不是 Dock 路径，也不是原生 Agent 身份。

新建或恢复 Agent 时，如果提示找不到指定名称的 Space 或 Workspace，请在所选宿主中创建这个本机容器，或将 `workspace_name` 改为已有的本机容器名称并重启后端。若提示无法查询列表，先确认宿主正在运行。查询失败不代表容器不存在。

以下示例选用 App。TUI 的 `executable` 为 `herdr` 命令。完整的三种注册见 `herdr-bot.toml`：

```toml
[core.agent_host]
active = 'app'
implementations.app.entry = 'agent-host/herdr-app/index.mts'
implementations.app.config = { workspace_name = 'bot-playground', app_executable = 'herdr-app', core_executable = 'hc' }
```

把 `workspace_name` 改为本机已有的默认 Space 名称。两个可执行文件可省略以使用上面的 PATH 命令，也可填写绝对路径。使用安装了 Pi／OMP 的 npm 全局目录并确保它在服务的 PATH 中；OMP 还需要 Bun。新建与恢复都不会因为 App 创建 Tab 的回执丢失而再次启动。能确认启动不代表已取得会话接入资格。

### 原生 agent 提醒

TUI 的 Task 固定扩展向对应 Pane 报告 agent 状态；App 的 OMP／Pi 将原生 OSC 7501 写入所选 App Tab 的 core 终端，不加载 TUI 状态扩展。App 需要支持 OSC 7501 的 agent 与 core；OMP 保持 `terminal.programStatus` 启用（默认），Pi 默认与终端协商（不要设置 `PI_PROGRAM_STATUS=0`）。

声音只由当前宿主决定。TUI 使用自己的 `[ui.sound]`，App 使用自己的 `settings.json` 中的 `sounds`；两端各自处理自定义声音和焦点抑制。herdr-bot 不播放声音；初始化 ready、connect-bot 会话状态和报告投递不是播音指令。复现和取证步骤见[原生提醒专项](agents/testing.md#原生提醒专项p47p48)。

### server 固定操作

在 `server` 内容页点击“启动”或“停止”，调用服务端预先配置的脚本。`[operations.start]`／`[operations.stop]` 可作为两端共享的固定绑定；如果两端需要不同脚本，另外成对声明 `[operations.app.start]`／`[operations.app.stop]`（两段均指定 `script` 与 `working_directory`），仅 App 模式使用该对绑定。

请求未结束时两个按钮都禁用。返回其他页面再进入 server，仍可查看最近一次反馈。`POST /api/operations/start` 和 `POST /api/operations/stop` 不接受自定义命令、路径或参数。已结束的调用返回 `operation`、`ended:true` 和下列结果：

| 响应 | 含义 |
| --- | --- |
| `outcome:"completed"`、`started:true`、`exitCode:0` | 脚本成功退出，无 `failure`。不证明后台程序已启动、就绪或彻底停止。 |
| `outcome:"failed"`、`failure:"not-started"`、`started:false`、`exitCode:null` | 未创建脚本进程。检查配置目录、脚本路径和 Windows 进程创建错误。 |
| `outcome:"failed"`、`failure:"failed-exit"`、`started:true` | 脚本进程已创建，但未观察到成功退出。`exitCode` 为非零或 `null`。 |
| HTTP 409 `operation-in-progress` | 忙碌拒绝，本次没有执行脚本，不排队。 |
| 无可用回执 | 结果无法确认。先核实现场，不把断线当作未执行。 |

操作失败或结果不明都不会自动重试。手动关机从 server 页确认；手动与监听完成触发共用同一个后端倒计时。监听中的会话离线但登记尚未清除时，仍阻塞自动倒计时。倒计时一旦开始，后续会话变化不会撤销安排；返回 tab、刷新或关闭页面也不会取消。

倒计时出现时，导航抽屉自动收起，焦点移至“取消关机”。点击该按钮或按 Enter、空格键提交取消，再等待后端明确确认。Esc 不会关闭提醒或取消关机。无响应不表示已经取消，电脑仍可能关机。执行已开始时取消会被拒绝。后端重启会清空尚未执行的安排，不会撤回已发出的关机指令。指令已发出不代表已经观察到断电；失败不会自动重试。参见[后端关机倒计时](adr/0005-backend-authoritative-shutdown-countdown.md)与[会话生命周期](adr/0006-server-authoritative-session-lifecycle.md)。

## Suite 管理与权威定义

### 复制一个 Suite 到另一台机器

先审查扩展、脚本、服务命令及 `env`、`headers`、URL 中的敏感值。只复制选定的 `<id>/` 到目标的 `[suites].directory` 下，不覆盖已有同名目录。保留目录名才能沿用已有引用。若要独立副本，复制时换用未占用的 ID。

在目标机准备外部依赖，按[包格式与路径规则](../meta-data/docs/usage.md#suite-管理与权威定义)核对相对路径和本机配置键。刷新可发现包和随包 Task，读取新增声明并补齐本机键则须重启。新建 Task 进入根文件，改动已有 Task 只写回原来源。删除 Suite 前核对预览中的包内 Task 和包外引用。确认会删除包内受管文件，保留外部引用、本机值和历史。不要复制认证、缓存或备份。配置检查不验证技能成员、依赖或服务连接，实际结果以宿主为准。

### OMP Suite 调试器（DAP）

#### Windows Rust / CodeLLDB 安装与使用

1. 从 [CodeLLDB v1.12.3 发布页](https://github.com/vadimcn/codelldb/releases/tag/v1.12.3) 下载完整 `codelldb-win32-x64.vsix`，不是 bootstrap 包。按 ZIP 解压，保留整个 `extension` 目录及其 LLDB、DLL 和脚本，不要只复制 exe。
2. 在本机配置 `[features.suite.dap]` 中设置 `codelldb = 'E:/实际解压目录'`，使 `${features.suite.dap.codelldb}/extension/adapter/codelldb.exe` 指向真实程序。启动补缺只添加配置项，不安装工具。修改配置后重启服务。
3. 打开 `code-implementation-omp`，核对包内的 [dap.json](../meta-data/suites/code-implementation-omp/dap.json)。其他 OMP Suite 合并 `adapters.codelldb` 时，也要在自己的 `setup.toml` 中[声明 `features.codelldb`](#随包配置声明)。保存并重启服务。用所选 Suite 发起新的 Agent。
4. 用带调试符号的 Rust 构建产物，例如 `cargo build` 后的 `target/debug/app.exe`。明确让 OMP 使用 `adapter: "codelldb"`，以该 exe 为 `program`，在源码设置断点，再继续、单步和读取变量；不是以 `.rs` 文件充当可执行程序。

[Suite 配置与装配检查](agents/testing.md#suite-配置与-task-api-格式)覆盖保存、修复和原生配置交付。它不启动 CodeLLDB，不能代替下面的原生调试验收。

交付配置覆盖 `args: []` 与 `connectMode: "stdio"`：CodeLLDB 不传端口参数时使用 stdio，不能保留 OMP 默认 `--port 0` 却按 stdio 连接。`launchDefaults.terminal: "console"` 使用内部控制台，避免无交互终端的 OMP 调试会话尝试附着 Windows 控制台而失败。Rust MSVC 的 PDB 可用，但 enum 解码存在限制。本次交付支持范围为 Windows x64 CodeLLDB/Rust；包虽可声明其他适配器，未因此验证其他语言，也未接入 Java。验收需实际命中源码断点、单步并读取预期变量；配置显示、路径存在和启动受理均不替代该证据。

### Task 单 Suite 选择与删除影响

在 Suite 编辑器选择删除，先核对两组 Task。包内 Task 会随包删除，即使它选择了其他 Suite。包外引用该 Suite 的 Task 留在原处，使用前需要改选 Suite 或恢复原包。如果清单不完整，先检查提示的来源文件。取消不会写入；确认后不会自动修复 Task 或 Bot 引用。

产品定向入口为 `cargo test --manifest-path backend/Cargo.toml --test suites --test suite_references`，页面用例见 `suites.spec.ts` 和 `suiteReferences.spec.ts`。隔离配置见[测试指引](agents/testing.md)。这些检查证明定义和引用管理，不证明原生资源消费。

### Scrapling MCP 安装与更新

`scrapling-pi` 在 [mcp.json](../meta-data/suites/scrapling-pi/mcp.json) 声明 `scrapling` MCP，并加载 `pi-web-access` 扩展。扩展安装和随包 Task 的本机设置见 [Scrapling 配置说明](../meta-data/suites/scrapling-pi/setup.md)。本包使用 `codemode: "on"`，不会修改现有 Task 的 Suite 选择。

通过 uv 安装官方 PyPI 包并准备浏览器依赖：

```powershell
uv tool install "scrapling[ai]"
scrapling install
```

包内定义使用 `"command": "${environment.features.scrapling-mcp}"`。默认通过 `PATH` 查找 `scrapling-mcp`。用 `uv tool dir --bin` 查看工具入口目录，更新 `PATH` 后重启服务。也可以[手动指定程序](../setup.md#手动指定程序)。

更新前结束使用 Scrapling 的 Agent，再执行：

```powershell
uv tool upgrade scrapling
scrapling install --force
```

Scrapling 0.5.1 的安装器下载 Playwright Chromium，但浏览器 MCP 工具使用 Patchright；两者版本不一致时还需安装 Patchright 对应的 Chromium。首次安装和升级后，在 Windows 上执行：

```powershell
$ScraplingPython = Join-Path (uv tool dir) 'scrapling/Scripts/python.exe'
& $ScraplingPython -m patchright install chromium
```

此命令从 uv 查询环境位置，不把本机绝对路径写入 MCP 定义。

重新发起选择该 Suite 的 Task。uv 管理包环境，浏览器使用安装器的默认存储位置；启动 Agent 不自动安装或升级。官方说明见 [Scrapling MCP](https://scrapling.readthedocs.io/en/latest/ai/mcp-server.html)。

## 动态脚本验收

产品内的 HTTP 和文件回归见[脚本测试指引](agents/testing.md#typescript-空白创建公开-http文件回归)。外部验证项目保留 `accept-rust-script-bots` 入口名；按[隔离与授权规则](agents/testing.md)设置 `$TESTER`、`$BOT`，并从对应产品 worktree 构建页面、`herdr-bot`、`herdr-fixture`、`herdr-paths` 和 `safe_shutdown_shell`，使用独占的绝对 `CARGO_TARGET_DIR`。Toolkit 也须使用本次指定 worktree 的已准备依赖和 OMP dock。

```powershell
python "$TESTER/run.py" --herdr-bot-worktree "$BOT" accept-rust-script-bots `
  --toolkit-worktree $TOOLKIT_WT `
  --backend (Join-Path $env:CARGO_TARGET_DIR 'debug/herdr-bot.exe') `
  --static-dir (Join-Path $BOT 'backend/static') `
  --native-entry (Join-Path $TOOLKIT_WT 'scripts/rust-script-acceptance.ts') `
  --isolation-config $ISOLATION_JSON --evidence-dir $NEW_EVIDENCE_DIR
```

路径须为绝对路径，证据目录必须尚不存在。隔离 JSON 指定 `externalMode:"controlled-protocol-only"` 和 `bun`、`node`、`piCli`、`piNode`、`ompBaselineRecordRoot`、`chrome` 的绝对安装位置。`piCli` 是安装版 Pi 的 CLI JS，`piNode` 须满足该安装要求；OMP baseline 仅供只读定位。不要使用用户认证、现有会话或 daemon。外部 runner 的输入参数不证明它已验证当前发布定义；按实际结果检查 TS/Bun 执行、真实 OMP／Pi 管理者工具及实际文件。受控编写者的 `abc`、`hello`、空串只能证明字节原样保存和交接机制，不证明模型理解或指南质量。

### H1／H2：只由用户确认

自动化不代签人工验收。使用明确授权的真实 Herdr、管理者会话和模型、当前生产后端和完整发布图，另备隔离定义、文件根、会话存储和数值回环服务。只授权创建和修改本例的 Bot，不运行目标业务，不使用受控 provider 或 fixture 冒充真宿主。

- **H1 正常交接。** 分别派发 `create_blank` 与 `save_bot`，核对派发回执、当前 execution、真实通知、`collect` 和管理者原生读取的 `baseline`／`handoff`、`saved`／`handoff`。通知与读回分别取证，不以 `collect` 冒充收到消息。两脚本均无 Agent 或 Tab；成功报告不自动完成，仍须管理者显式 `complete`。完整读回 Bot、真实 revision、未变目标和完成记录。由用户判断管理者是否准确解释派发、报告和交接。
- **H2 部分保存与重跑。** 在另一个独占 Run 用本例拥有的 `handoff.json` 碰撞造成保存后的材料失败。核对真实 `canComplete:false`、可读的 `saved`、已变 revision、`write`／`readBack` 成功与 `complete` 拒绝；不得自动失败、重跑、回滚或刷新 baseline。只解除本例碰撞，经管理者显式 `fail` 和用户确认 `retry`。新 execution 使用原 baseline 时须报 `revision-conflict`，即使四段正文相同；旧报告和输出不授予新执行完成资格。确需继续时另取授权建立有效基线，保留原错误、新旧 execution 和原始文件。由用户判断管理者是否正确解释部分效果及重跑边界。

保留实际身份、授权、原生工具结果和通知、公开完整配置与 revision、原始材料字节和真实绑定、当前与旧执行事实、拒绝和完成记录。记录实际观察窗口，区分业务失败与清理错误；缺真实授权或证据保持未验证。
