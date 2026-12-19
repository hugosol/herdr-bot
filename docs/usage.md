# 使用与部署说明

本页保留部署、页面操作、历史迁移与开发验收；执行所需的共享约定见 [Task、Suite 与 Chat 参考](../meta-data/docs/usage.md)。

发布版见[安装、初始化与升级](GETTING-STARTED.md)。从源码构建或生成两个 ZIP 见 [README](../README.cn.md#构建与运行)。显式指定的 `--config` 优先。否则服务先查找 EXE 旁的 `herdr-bot.toml`，仅在文件不存在时查找当前工作目录。从仓库根目录执行 `cargo run --release --manifest-path backend/Cargo.toml --bin herdr-bot` 即可使用这一回退。

源码版与发布版默认只监听 `127.0.0.1:18787`。允许局域网访问后，其他设备可使用服务启动日志中的 `http://herdr-bot.local:<端口>/`。名称无法解析时，使用服务主机的局域网 IPv4 地址。手机上的 `127.0.0.1` 指向手机自身。服务没有身份验证，只在可信局域网使用。

## 普通 Chat 历史迁入 SQLite

仅当需要保留旧的普通 Chat 历史时执行一次。**启动服务不会导入旧文件**。`herdr-bot.db` 不存在时会新建空库，即使有 JSON 归档也不会自动恢复。

1. 停止后端和其他写入者，备份整个运行数据目录。只用 `core.roots.data` 指定该目录。旧部署如曾自定义路径，手动核对并迁入约定位置：`zones.json`、`workflow-runs/`、`suites/`、`pi-durable-native/`、`session-history.json` 以及相邻的 `session-history.*` 账本。不要把原生会话正文移入历史库。
2. 从系统和本机 TOML 删除 `data_directory`、`sessions.history_file`、`zones.registry_file`、`scheduler.run_directory`、`core.roots.suite_resources`、`suites.generated_directory`、`core.chat.pi-durable.data_directory`。旧键会阻止启动。
3. 在首次使用新版写入历史**之前**，从仓库根运行以下命令，替换为实际运行数据目录的绝对路径。发布版使用 `import-chat-history.exe --data-directory <目录>`。

   ```powershell
   cargo run --locked --manifest-path backend/Cargo.toml --bin import-chat-history -- --data-directory 'D:\Apps\herdr-bot\.data'
   ```

4. 核对导入和跳过的记录。仅支持含 `chats`、`sessions` 的版本 1 目录；无法可靠映射的单项可能跳过。组级工作目录、来源 Task 和发起选项不再保存，也不复制给成员。任一历史表非空时拒绝导入，不合并或覆盖。导入失败保留原文件供排查；若已提交但归档失败，只处理归档，不重复导入。
5. 确认源文件已移入 `archive/` 后启动服务，检查历史、备忘和会话归属。归档可能包含敏感输入，请妥善保管。其他业务仍使用原有存储。

## Orchestrate 平台支持与工具权限

在 **Orchestrate** 入口通过 **对话** 和 **历史** 子 tab 切换。该入口目前由 pi-durable harness 承载；页面功能与 harness 类型是不同概念。历史列表展示 chatId、名称、状态、zoneId 和 conversationId；点击名称查看正文，点击 **Resume** 返回对话。普通 pi 和 OMP 的历史仍在 **chat** 入口。

**Orchestrate** 历史先搜索完整目录，再按每页 50 条展示。**chat** 历史在所有分组和未分组会话中搜索 Chat 名称、原生会话名称、发起名称及已保存的备忘，不搜索 ID。按字面包含匹配，忽略首尾空白与 ASCII 字母大小写。任一成员匹配就显示完整分组，按首次收录时间倒序，每页 50 条。改变搜索条件返回第一页，翻页保留关键词；操作前请先保存备忘，切换搜索或翻页会丢弃草稿。多页列表在顶部和末尾都可翻页，翻页后回到列表开头。

普通对话没有编排区域。有委派时，打开 **会话树** 可以在根会话和各层 Map 管理会话之间切换。树保留 chief 直接委派的独立 Task，但它们不能切换正文。选中管理会话后，旁边只显示本次 Map 调用的节点、状态和输出。展开节点可查看批准、收集、报告和技术详情。只含根管理会话时，直接打开 **执行详情**。收起区域不会切换会话或停止执行。

桌面端首次打开时，编排区随内容增高，最多占会话区高度的 35%。拖动下方分隔线，或聚焦分隔线后按上下方向键，可调整高度。浏览器会分别记住手动高度和开合状态。窗口变矮时，编排区会缩小，为消息和输入框留出空间。

手机端进入会话时，底部抽屉默认关闭。点击 **会话树** 时，普通根会话先显示导航树，管理会话直接显示执行详情。选择树中的管理会话会同时切换对话和详情。点击 **返回会话树** 只改变抽屉内容，不切换对话。选择普通根会话会关闭抽屉。点击顶部把手可在半屏和接近全屏之间切换，也可上滑把手放大、下滑关闭。再次进入只记住高度档位。

点击节点旁的 **子 Map ↗** 进入对应的管理会话。点击 **返回父 Manager** 回到上一级，点击树中的根会话回到根正文。目标会话尚未建立时不能跳转。

切回之前看过的 conversation 时按 conversation id 重新读取最新正文，不预取其他分支。在同一页面内，向上阅读的位置、节点展开状态和详情滚动位置会保留；原本跟随最新消息的会话仍跟随最新消息。Chat 不是 ready 或已释放时不能切换，沿用现有不可用提示。**中止**和**释放会话**仍按整个 run 工作，不因选中子边而改变目标。

页面刷新或 SSE 重连时，运行实例仍存活则恢复当前 focused conversation 的选中和正文；后端重启或 Resume 后从 Chat 自己的 conversation 开始，不保留旧 focus。重复选择同一 conversation 不会重新建立 watch 或重置正文；切换确认前输入区禁用，切换失败保留原正文和选中并显示错误，旧 conversation 的迟到帧不会进入新正文。

输入区跟随选中的 conversation：草稿、待重传内容和接纳回执按 conversation 保存，向子 Map manager 发送不会改变根 conversation 的正文或输入目标。Chat 不是 ready 或已释放时输入区不可用，沿用现有不可用提示。

会话树优先显示生成中、工具中、等待中、运行后、空闲或失败。空闲不表示 Map 调用结束。调用结束或取消后显示终态。生成中和工具中使用流动动画；等待中、运行后、空闲和失败保持静态。系统启用 reduced motion 时全部使用静态文字，不播放流动动画。Map 内的 Task、脚本和结束节点只在执行详情中显示。

标题栏的 **失败** 数量统计当前编排运行中仍失败的节点，包括嵌套 Map。分支数字包含其子分支，不重复计入总数。点击数量可展开会话树并定位第一个失败的 Manager；会话不可用时只高亮对应分支。后台失败不会切换对话或打开已收起的区域。每次执行尝试首次失败时，节点详情自动展开一次。手动收起后，重复更新不会再打开它。重试后按新尝试计数。

对话页在 PC 上并排显示会话列表与正文；手机和平板通过 **切换会话** 展开列表。输入区保持在正文下方，Enter 换行，Ctrl／⌘ + Enter 发送；切换 Chat 保留各自草稿。向上阅读时不自动跟随新回复，点击 **回到最新** 恢复跟随。助手回复支持 Markdown。全部工具调用都显示单行摘要，展开后查看参数、结果或错误；未知工具也不会隐藏。参数和结果各最多显示 8,000 字符，错误最多显示 2,000 字符，截断处有提示。详情最高 320px，内部滚动；原始持久记录不截断。工具结束不等于业务完成。

脚本型 Bot 的工具调用下方默认显示**脚本输出预览**。展开 Map 执行详情中的脚本节点，也能看到当前执行尝试的预览。重新执行后，旧工具记录仍保留原尝试的输出。预览合并标准输出与标准错误的最近五行，尚未换行的内容也会更新。每次执行独立保留预览，成功、失败或取消后仍可查看；刷新、重连及查看历史会恢复已保存的内容。预览只供用户观察，不进入模型上下文、collect 或成果报告，也不改变成功判定。预览以纯文本展示并过滤终端控制序列，每行最多保留 512 字节，超出显示省略号；不提供完整日志。后端中断后只能恢复已保存的内容，预览不能证明脚本仍在运行。未采集过输出的历史调用显示“无已保存的输出预览”。

**中止**停止当前轮次，**释放会话**结束运行并等待退出确认；释放不删除持久历史。输入已接纳不等于模型已回答；提交结果未知时不自动重发，只能点击 **按同一请求重传**，沿用原请求标识与原文。

pi-durable 裸连 Chat 目前仅支持 Windows；Linux 尚未适配或验收。未来适配建议使用 systemd/cgroup 管理进程树。整个服务位于同一个 cgroup 并不等于能按 Chat 单独隔离和释放：结束整个组也会影响其他 Chat。应为每个 Chat 建立独立的 cgroup 边界，并确认所属后代已退出后再解除占用。Linux 的 `PR_SET_PDEATHSIG` 只向设置过它的直接子进程通知父进程退出，不会自动传递给全部后代，不能替代完整的进程树清理。

工具以服务账户的权限在主机上执行，没有权限沙箱；选择 zone 只是选择工作目录，不限制可访问的文件、命令或网络。强制结束进程不是副作用回滚：已发生的写入、命令或外部请求不会被撤销，尚未持久化的对话片段可能丢失。不要依赖释放来撤销操作或保证零数据丢失。

裸连不使用 Pi Suite、扩展或 connect-bot，也不获得 chief 或 workflow 的 agent 权限。Direct、App 和 TUI 发起的 Pi 或 OMP 会话都须通过 connect-bot 确认接入。启动了 agent 或找到了原生会话，不代表发起或 Resume 已成功。接入未确认时应先检查所选宿主的终端，系统不会自动重复启动。

### Orchestrate 中的 chief 与 Map 编排

普通裸连 Chat 不加载业务角色。要使用原生 chief 或 Map，先在配对的 pi-pidgin 仓库构建模块：

```sh
bun run build:native-workflow -- --outfile C:/owned/native/durable-workflow.mjs
```

构建产物放在部署目录，不要放仓库的 `dist/` 或 `.data/`。在 herdr-bot 本机配置中沿用 `[core]` 的 `node`，填写模块路径，然后重启后端。Map 使用已有的 `scheduler.map_directory`。

```toml
[core.chat.pi-durable]
auth_file = 'C:/owned/native/auth.json'

[features.chat.pi-durable.native_workflow]
module = 'C:/owned/native/durable-workflow.mjs'
```

- **chief bot**：创建 `agent=pi-durable`、类型为 chief 的 Task，选择模型与思考级别，不选择 Suite 或初始 Skill。在弹窗中选中该 Task，在请求中指定 Map 的 JSON 文件名，例如 `deliver.json`。已有当前 chief 时，按钮直接打开对应会话。重启后端后，可新建 chief 或从 Orchestrate 历史明确 Resume 原 chief。
- **scheduler**：选择 `agent=pi-durable`、类型为 manager 的 Task。确认发起预览后创建独立根 Map，不经过 chief。manager Task 不从普通 Chat 发起窗口直接启动。

每次 Map 调用只加载并冻结自己的定义。根 Map 审批预览与实际委派使用同一份定义；嵌套 Map 到派发时才读取。已经创建的调用恢复时使用冻结定义，不受目录中后续修改影响。尚未创建或以后再次创建的子调用可以使用更新后的定义。不会启动前读取所有子 Map，也不维护另一份配置版本目录。

Map 的 Bot 引用继续选择目标。嵌套 Map 由 pi-durable 原生流程执行，不要求 manager Task 编排。Pi/OMP 节点沿用原有 Task 与 Suite 启动入口；它们需要的 zone、工作目录、提示与工具配置由原有启动链处理，不复制为 durable 配置系统。节点成果仍须通过原有审批和报告入口交接。原生流程接收这些事实，不以外部 Chat 退出代替节点完成。当前原有 Map 接入使用一个派发名额，支持具名参数、Script Bot 和 end node。真正的 Run 文件输入、`auto_close` 和多派发名额尚未支持或验收，依赖这些能力的配置不能静默按单名额上线。

原生管理者的模型和基础扩展选择仍受存储配置约束。旧格式的工作流历史不能查看或 Resume，不会自动迁移。文件工具及外部执行沿用各自宿主权限，不提供额外沙箱。

原生对话中的审批没有截止时间。**关闭**或 Escape 只收起窗口，通过 **查看待审核操作** 再次打开。拒绝 Map 委派时，先点击 **拒绝本次操作**，可填写反馈，再点击 **确认拒绝**。点击 **返回** 不会提交决定。断网、页面刷新或执行进程重开不创建新审批。结果未知时，**按原决定重试批准／拒绝**只重送原审批 ID 和原决定。浏览器保留的重送信息不是已接受的审批事实。错误运行、失效请求或相反答复不会覆盖原决定。

原生模块只读认证文件，不写入或刷新 OAuth token。凭据失效时先在提供凭据的客户端完成登录。使用服务原有的可信网络边界，不增加审批人权限模块。

选择 Map 管理会话后，在 **执行详情** 中查看本次调用。状态条表示各状态的节点数量占比，不是剩余时间。节点按调用时的定义顺序排列，执行成功不等于已完成交接。展开节点可分别查看批准方式、收集情况、最新报告和输出路径。最终输出列在节点下方。顶层 Map 完成后，原生运行把结果提交给 chief，由 chief 呈现；不会因此自动委派下一项工作。内部子 Map 完成仍须向父节点独立交接。原生入口不支持失败重试、完整取消矩阵或历史迁移。

## 本机根目录与解析规则

源码版和发布版首次启动时都在 `herdr-bot.toml` 旁生成 `config.toml`。打开 **Config**，按[本机填写说明](../setup.md)填写 toolkit、OMP 和 Pi 目录后重启。系统配置 `herdr-bot.toml` 通过顶层 `local_file` 指定本机文件，位置相对服务配置目录。启动时按部署根和各 Suite 包的 `setup.toml` 补缺，不覆盖已填值。隔离部署可以省略 `local_file`，将全部设置放在自己的服务 TOML 中，服务不会将声明写入主文件。

旧源码版如果只需更改文件名，停服备份后将 `config.local.toml` 重命名为 `config.toml`，再启动新版。若两个文件都存在，先核对并合并设置，不要直接覆盖。服务只读取 `local_file` 指定的文件，不自动查找旧名。

两份文件在启动时合并。同名表逐项合并，本机标量和数组覆盖共享值；缺省项使用服务默认值。提示词直接引用同一份已加载配置，例如 `${core.roots.project}`，仅供提示词使用的文字可放在 `[core.values]`。修改这两份文件后均须重启，页面和提示词不会提前使用尚未生效的内容。不要在普通参考值中保存凭据。

- `core.roots.project` 定位项目；`core.roots.meta_data = '${core.roots.project}/meta-data'` 定位定义与共享文档；`core.roots.data = '${core.roots.project}/.data'` 定位运行数据。各根也可独立改为绝对目录，不需要新增配置文件。
- 交付配置中的 Task、Bot、Map、Suite 包及运行说明引用 `core.roots.meta_data`；历史、zone 登记、Run 和迁移标记引用 `core.roots.data`。运行数据路径由此根目录统一推导。静态页面仍通过 `core.roots.project` 定位。已有部署升级前先[在停服副本迁移](#在停服副本迁移配置与随包-task)。
- zone 本机绑定、Chat 历史及 Run 中的实际路径仍属于运行数据，不随配置迁移或改写。

本机配置按 `core`（基础功能）与 `features`（按功能资源）分层，第二段表示用途。`core.roots` 保存基础目录，`core.server` 保存监听地址，`core.agent_host` 保存宿主设置，`core.chat` 保存固定接入工具与 agent 目录，`features.operations.streaming` 指向固定按钮使用的脚本目录，`features.roots.zone_parent` 指向新建 Zone 的父目录。Suite 资源按 `features.suite.skills`、`mcp`、`lsp`、`dap`、`extensions`、`repositories` 分类；代理位于 `features.server.proxy`，清理参考目录位于 `features.cleanup.temp`。Suite 也可以使用自行命名的 `features` 分组。启动不会因未使用的功能配置缺失而失败，使用受影响的功能时再检查对应值。

### 随包配置声明

新建或升级 Suite 时不会自动生成声明。作者可在 Suite 目录中手动创建 `setup.toml`，并在 `setup.md` 说明每个键的用途、外部工具及安装方法。它使用本机文件的 TOML 结构，包只能声明 `features`。部署根的声明还可提供 `core`。多个包可以独立声明同一键，不会自动加包名前缀。

```toml
[features.translate]
repository = "/*unset*/"
skills = "${features.translate.repository}/skills"
```

启动时汇总全部声明。请在本机文件中把 `repository` 的占位符换成实际目录，保留派生表达式。引用可以是整个值或带相对后缀的前缀，可以逐级传递，不能循环。`core` 不得依赖 `features`。路径相对提供值的文件解析。只有完整字符串 `"/*unset*/"` 表示未填，空字符串、`false`、`0` 和空数组都是已赋值。

声明只补缺键和未填值，不覆盖本机选择。不同声明给出不兼容的值时，服务跳过冲突分支并列出来源；填写本机值不能消除声明冲突。移除 Suite 不会清理本机配置。只使用可信的包，启动不会检查软件是否已安装。

共享文件中的 `[sessions]`、`[scheduler]`、`[tasks]` 等业务段保持原名，只更新其中的引用，例如 `${core.roots.meta_data}/tasks.json`。Config 页面按原始 TOML 层级显示这些分组。

以下迁移步骤适用于旧源码部署。发布版升级请使用[升级包](GETTING-STARTED.md#升级并保留数据)。

1. 按[本机填写说明](../setup.md)将本机设置移入 `core` / `features`。旧顶层 `listen_addr`、`proxy`、`herdr`、`roots`、`values` 不再接受：监听地址改为 `core.server.listen_addr`，代理改为 `features.server.proxy`，宿主设置改为 `core.agent_host`，提示词文字改为 `core.values`。原来的路径根按用途归类，并同步更新 Task、Bot、Map、Suite 和工具定义中的完整引用名称。
2. 将服务 TOML 的 `paths_file`、`prompts_file` 替换为 `local_file = 'config.toml'`。更新定义中的引用，例如 `${herdr-bot-path}` 改为 `${core.roots.project}`、`${herdr-bot-api-url}` 改为 `${core.values.api_url}`、`${local-temp-path}` 改为 `${features.cleanup.temp}`。
3. 保留旧本机文件的离线备份后重启，打开 Config 核对各文件的原值。新服务不接受旧字段、不读取旧词典，也不自动改写用户定义或历史。

只读查看根解析结果：`cargo run --quiet --manifest-path backend/Cargo.toml --bin herdr-paths -- --config herdr-bot.toml`。它输出 JSON，不启动服务或创建业务目录。`--paths` 仍用于隔离验收的独立依赖根清单，不是服务的第二套配置源。隔离验收如何指定依赖位置见[测试指引](agents/testing.md)。

### Config 只读页面

在配置组打开 `config`。页面按文件分区，所有 TOML 都按对象与数组层级展示 key/value：每个文件的根级普通值排在分组前，对象缩进，数组成员分别分组，非空集合默认展开并可折叠。排序不改变数组成员顺序。带点号等特殊字符的字面键保留引号，不误拆为嵌套字段。覆盖服务 TOML、配置的本机 TOML 和 Task 选项目录 TOML，不列出构建清单或 JSON 业务定义。

下方文件树只显示各文件明确写出的 TOML 值，不合并文件、不补默认值，也不展开 `${core.roots.project}/meta-data` 等根引用。即使本机文件覆盖某个值，服务文件分区仍显示原值。服务文件和本机文件的内容以启动时读取的版本为准，改盘后须重启才会显示新值。Task 选项目录随页面请求重新读取，不需要重启。读取失败时，页面在该文件下显示错误，不显示为空配置。

展开「配置诊断 → 声明来源」，可以按键对照每份 `setup.toml` 的声明值、本机配置文件中的原值和本次启动的生效值。用 `${…}` 引用其他键时，本机一栏保留表达式，生效一栏显示解析结果。多个包声明同一键时只列一次本机值和生效值。本机覆盖、待填、引用失败和声明冲突会分别标注。声明有冲突时，已有的本机值仍可能生效。仅配置模式下不显示业务生效值。敏感值及其解析结果会隐藏。

页面不提供编辑、保存或配置重载。浏览器通过 `GET /api/config/mode` 判断运行模式，通过 `GET /api/config/source` 读取原值和诊断。正常模式下，供 Agent 参考的 `GET /api/config` 返回合并并解析后的有效配置。`${core.values.api_url}` 取自实际绑定的 HTTP 地址和端口。通配地址分别使用 `127.0.0.1` 或 `[::1]`。无需填写该键，旧手填值不会作为后备地址。接口不接受任意文件路径。不要在普通配置值中保存凭据，即使页面会隐藏凭据字段。

Task 来源问题以最近一次读取为准。两个模式都可以在 Config 重新读取根文件和各包的 `tasks.json`。文件损坏时按路径修复；ID 重复时核对每个名称、文件和位置，保留正确的定义。重新读取不会改动本机配置，也不会更新启动时的配置值或诊断。

核心配置未填或引用无效时，若产品提供了可用的页面和监听端口，服务只在本机回环地址开放 Config。此时不读取 Task 选项，不启动业务数据库、AgentHost 或调度，其他操作接口不可用。按页面提示修改文件并重启。主配置无法读取、页面无法定位或端口被占用时，请查看启动错误。

## 定义数据与运行数据

### 四字段 Bot 定义切换

先停服并按实际服务配置定位在线 Bot／Map 根，以及启动时可能检查的历史布局导入源根（下节只说明默认布局的相对位置）。把尚未迁入的定义放在所有这些范围之外的离线 backup；不要把备份放到在线路径或提供给任何启动导入。历史布局升级不是新格式切换入口，也不能代替受控移动与逐项迁入。服务不搜索离线 backup，不把旧字段解释成新格式，也不自动迁入未选择业务。逐项保留 Bot ID、分组、目标及 Map 文件名；先在实际实现、公共协议及能力摘要之间归好旧知识，再迁入需要的定义。若需隔离使用创建／修订能力，应仅安装所需的新格式定义，不将旧目录问题当作空目录或忽略唯一绑定冲突。实际移动、停服及保留范围另行核实和授权。

### 从旧定义布局升级

1. 停止旧服务并备份。将服务配置放在原布局的根目录，不让新旧服务同时写入定义。旧源位置总是相对服务配置，不随 `core.roots.data` 迁移。
2. 当配置指向该目录下的新默认位置时，新版本启动会分别复制 `.data/tasks.json`、`.data/bots/` 和 `.data/workflow-maps/`，保留完整内容和旧源。其他运行数据不搬动，显式配置的其他目标不自动导入旧默认数据。
3. 启动先检查所有待迁项目的冲突，再复制。新旧同时存在时，目标必须与旧源完整一致，目录增减文件也算冲突；链接、junction、异常文件类型及 I/O 错误都会阻止启动。保持停服，备份并确定权威版本，让目标与旧源一致或移走冲突目标，再启动。不要盲目覆盖。没有跨文件事务；写入中途失败可能已完整复制部分项目，排除错误后可重启确认，不会覆盖已有内容。
4. 切换成功后在 `core.roots.data` 记录 `.definition-layout-v1-tasks`、`.definition-layout-v1-bots` 和 `.definition-layout-v1-maps`。此后只读写配置的新位置，旧备份不会重新填入已改动或删除的数据。不要删除标记来刷新定义。升级后核对 task、bot 和 scheduler 列表；原生会话与 Run 历史不改写。

旧 zone 路径引用和旧文件交接格式不在启动时自动转换。先停服、确认实际数据目录并备份。为每个旧 zone 明确分配稳定 ID 和本机路径，更新登记为 `{id,path}`、node `zone` 为 ID、直接文件输入为相对 `path` 和可选 `zone_id`；不根据目录名猜测。交接格式见 [scheduler 文件规则](../meta-data/docs/scheduler.md#文件输入与输出规则)和[运行说明](../meta-data/docs/workflow-runtime.md)。升级到冻结定义前，停服并将旧 Run 完整目录移出在线 `workflow-runs/`，保留所有原始文件，不从新版定义补造历史副本、成果或关联。部署匹配的 Toolkit，不混用新旧 report 参数。

## 脚本空白 Bot 创建

真实 Task／Map 的成功与拒绝实例、在途 HTTP 返回和实际文件消费者证据可用[后端隔离回归](agents/testing.md#typescript-空白创建公开-http文件回归)重现。记录型外部宿主只证明协议；不等于真实 manager 会话或页面验收。

## 界面外观

状态不能只靠颜色辨认。节点使用形状区分批准模式，Git 变更提供状态说明，diff 保留 `+` 和 `−` 标记。屏幕阅读器可读取完整标题、操作对象和当前分组。正文与代码使用本机字体，不请求外部字体。系统的“减少动态效果”设置关闭非必要过渡，不延迟操作或状态反馈。

## 页面导航

外侧导航提供两种布局，内部页面与编辑方式相同：

- **紧凑布局**（默认）：顶部显示一组入口。日常工作组按 `Orchestrate / chat / zone / trigger` 排列，配置组是 `task / suite / bot / scheduler / config`。在导航条内左滑打开配置组，右滑回到日常工作组；内容区滑动不切组。
- **展开布局**：点击左上角布局按钮，在侧栏同时显示两组入口，直接选择目标。

布局按钮只改变外侧导航，不重新加载页面，不清空当前编辑或筛选状态。桌面端用 `?layout=expanded` 指定展开布局，`?layout=compact` 或无参数指定紧凑布局；切换会原地更新地址，不增加浏览器历史记录。宽度不超过 700px 时始终使用紧凑布局，点击左上角按钮可打开覆盖式导航，选择入口、点击遮罩或按 Esc 收起。手机操作不改写桌面布局偏好。返回紧凑布局时显示当前页面所属组；同一页面期间切换分组会记住每组上次访问的入口。

首次打开和普通刷新默认进入 **Orchestrate → 对话**，刷新保留 URL 指定的布局。要查看普通会话，请选择第二个入口 **chat**。打开 `#chat/history/<编码后的 Chat ID>` 深链时直接进入对应的 Chat 历史；带 HTML 阅读位置的链接仍恢复文件和阅读位置。scheduler 发起与角色 Task 前提、三份记录及启动失败处置见[Map Run 运行说明](../meta-data/docs/workflow-runtime.md)。

`bot` 是共享 Bot 管理功能的独立入口。Task 列表右侧与 Scheduler 的 Map 明细标题下方显示关联 Bot：唯一关联时点击即切换到 Bot 入口并打开明细；无关联时显示不可点击的“无关联 Bot”，多个关联时显示不可点击的“关联冲突”，不任意选择，也不新增保存限制。Map 此处只查找执行目标为该 Map 的封装 Bot，不列出其节点使用的 Bot。

关联按钮显示目标类型与名称。在 Bot 明细点击目标按钮可打开已保存的 Task 或 Map；未绑定、目标不存在或读取失败时不能跳转。关联跳转会直接丢弃受影响的草稿，不自动保存或弹出离开确认。先保存需要保留的改动。普通离开确认不变，切换导航布局不会离开编辑页。

Task 列表名称、Bot 明细名称和 Scheduler 的 Map 明细标题旁均提供铅笔按钮，可直接修改对应 Task 名称、Bot 名称或 Map 的 `title`。点击后在原位输入，只有按 Enter 才保存去除首尾空白后的名称；输入法选词时的 Enter 不保存。失焦、Escape、切换页面／明细或打开其他编辑／操作弹窗均取消未提交的修改；空名称或与原名相同不发送请求。保存失败会显示错误并退出输入，保留原名称；只有后端成功后才更新显示。Task 原有“编辑”三步流程和 Bot 原有完整编辑入口保留，Scheduler 原“修改显示名称／保存名称”入口移除，统一使用标题旁铅笔。

改名允许重名，不改变稳定 ID、文件名、引用关系或既有 Chat／Run 名称；修改 Map 标题也不修改 Bot 自身名称，Bot 的目标名称从 Map 读取，不另存副本。保存后以服务端返回值更新列表与明细。Map 并发修改造成版本冲突时需重新加载后编辑，不覆盖他人的修改。Bot 与 Scheduler 保留各自的刷新操作。

右上角的 `server` 按钮在同一页面打开独立内容页，不打开新窗口；右上角原按钮变为“返回”，点击后回到进入前的入口并恢复为 `server`，内容区不另设返回按钮。键盘可用 Tab／Shift+Tab 聚焦可见入口，Enter／Space 激活，方向键及 Home／End 在可见入口之间导航。进入 server 后焦点移到返回按钮，返回后恢复到此前入口。紧凑导航切组使用横向滑动及回弹过渡，布局展开／收起保留淡入效果；减少动态效果的系统设置会关闭自动过渡，但保留手指直接拖动反馈。

### Zone 目录浏览与管理

Zone 列表显示目录名、稳定 ID 和服务器完整路径，可按名称、ID 或路径搜索；标题旁的数量为当前匹配数／登记总数。点击目录行进入只读文件浏览，点击“发起 Chat”仍以该行稳定 ID 打开创建窗口。Git 待提交数量使用蓝色纯数字角标，与领先 upstream 的数量分别显示；冲突保留警示色，悬停或辅助技术可读取完整状态，不把未知状态当作零。目录行不再另显示“浏览 →”文字，点击入口保持不变。

“登记已有目录”绑定服务器现有路径；“新建 Zone”仍受服务器创建父目录配置限制。取消登记需要二次确认，弹窗标明目标 ID 与路径；取消或按 Escape 不发送移除请求，确认后仅移除登记，不删除文件。登记与新建弹窗同样支持 Escape 关闭及焦点返回，请求进行中不能关闭。

电脑端文件浏览保留目录树／文件预览分栏，手机端保留目录与内容的单窗切换及返回按钮。进入目录从页首显示，返回列表恢复原滚动位置；搜索条件保持。Commit 和 Sync 会在变更页上方弹出确认框，背景变暗但仍可见。点击“取消”或按 Esc 可返回审查，不会提交或同步，已填写的提交信息会保留。

变更视图的文件区默认按树形显示，只包含待提交文件及其父目录。点击“树形”或“列表”切换显示，不改变变更范围、当前选中文件、diff 或提交行为。目录默认全部展开，目录优先，同层按名称排序；点击目录仅展开或折叠。树形按新路径放置接口已识别的重命名项，并标注旧路径，不自行合并新增与删除。

显示方式与折叠状态只在当前 zone 页面内保留，切换树形和列表不会清空折叠状态。重新进入 zone 或整页刷新后恢复默认，不保存浏览器偏好。手机端的文件区也提供切换，文件与 diff 仍采用单窗返回流程。

### 选择 Herdr 宿主

在本机配置的 `[core.agent_host]` 中用 `active` 选择 `app`、`tui` 或 `direct`。发布版的 `agent-host/` 中，`direct/`、`herdr-app/` 和 `herdr-tui/` 分别包含入口 `index.mts` 和实现 `seams.mts`。共用接口见 `agent-host/seams.d.mts`，运行时引用 `lib/agent-host-sdk.mjs`。保留这两个目录的相对位置。源码版沿用仓库的 `agent-host/` 及其 SDK。两种布局都以 `core.roots.project` 为准，未设时以主配置目录为准。

三种方式都需要支持原生 TypeScript 的 Node.js，推荐使用 LTS 版本。运行时低于 `toolchain.node.minimum_version` 会警告并尝试执行，不锁定补丁版本。发布版预选 Direct，未配置托管方式时也默认 Direct。显式选择无效、入口缺失或配置错误都会阻止服务启动。修改选择后重启，新发起和恢复使用新的宿主，不迁移运行中的进程。

**从旧配置升级：** 先停止服务并备份配置。新版主配置已有 `core.agent_host`，优先于旧 `[core.herdr]`。升级前把原宿主、工作区和命令显式写入本机 `core.agent_host`。只有没有任何 `core.agent_host` 的旧布局才会自动转换 `[core.herdr]`，原 `backend = 'app'` 保持 App，原 `tui` 或省略 `backend` 保持 TUI。主文件和本机文件分开配置时，合并后的宿主设置写入含旧段的本机文件。改写会重新排版 TOML 并移除注释，原始字节保存在各文件旁的 `.pre-agent-host` 备份中，请按配置文件同等保护。若备份冲突或写入失败，按启动错误核对原件和备份，勿直接覆盖。再次启动不会从备份重新导入。

App 模式下，`HERDR_APP_HOME` 指向所选窗口。新 Tab 中的启动包装器通过 core 已有的 `HC_TERMINAL_ID`、`HC_TERMINAL_SOCKET` 发布本次终端来源；后端核对创建回执、启动凭据、core 身份及进程归属后，后续 `hc` 调用显式使用该端点，不按后端默认 `HC_SESSION` 猜测实例，也不依赖旧终端的 `herdr.space`、`herdr.tab` 标签。`core_executable` 只选择配套 CLI，不选择目标 core。仅关闭 App 窗口不会退出 core。短终端地址相同、App Tab 回执或启动来源上报都不能单独证明原生会话身份及输入就绪。来源缺失、core 或进程改变时停止操作，不切换到默认 core、不重放创建。App 的聚焦和关闭仍通过现有公开接口执行；外部校验不等于 App 内原子绑定操作，并发重启或移动下无法确认的结果保留为未确认。无需修改或替换 herdr-app、herdr-core。

`workspace_name` 是默认容器名称的唯一来源：TUI 匹配 Workspace label，App 匹配 Space name。发起和恢复时先按工作目录末级名称精确匹配；无法取名或确认没有匹配时才查找唯一默认容器。查询失败、名称歧义或默认容器不可用时不启动。它不是 zone 路径，也不是原生 Chat 身份。

新建或恢复 Chat 时，如果提示找不到指定名称的 Space 或 Workspace，请在所选宿主中创建这个本机容器，或将 `workspace_name` 改为已有的本机容器名称并重启后端。若提示无法查询列表，先确认宿主正在运行。查询失败不代表容器不存在。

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

### 在停服副本迁移配置与随包 Task

仅供已有部署在升级前演练。全新安装不执行。工具不检查后台进程。`--confirm-stopped` 表示操作者已停止服务和所有写入者。不要把命令指向工作树或运行中的部署。

1. 另行备份原版本和部署文件。在受限目录准备独立副本，保留 `herdr-bot.toml` 和它指定的 `config.local.toml` 或 `config.toml`。按原样复制根 `setup.toml` 及 `meta-data` 下的 `tasks.json`、`task-options.toml`、`suites/`、`bots/`、`workflow-maps/`，不存在的定义不补建。只复制定义，勿复制凭据、数据库或历史。工具按这些固定相对位置操作，不跟随配置中的外部路径。自定义布局须先将实际定义按此布局放入副本，记录原位置供人工核对。
2. 发布版从升级包解压 `migrate-distributed-configuration.exe`，按[发布版迁移步骤](GETTING-STARTED.md#在停服副本迁移配置与随包-task)操作。源码版从新版本仓库的 `backend/` 构建一次。以下 PowerShell 示例使用两个互不包含的绝对目录。备份目录须不存在，父目录须存在。备份含配置和定义原文，不要提交或分发。

   ```powershell
   cargo build --locked --example migrate-distributed-configuration
   $tool = './target/debug/examples/migrate-distributed-configuration.exe'
   $paths = @('--root', 'D:/migration/copy', '--backup-directory', 'D:/migration/originals')
   & $tool @paths
   ```

3. 核对预览的文件、备份和 Task ID。`core` 下的 `operations.streaming`、`roots.zone_parent`、`roots.myhub` 和 `chat.pi-durable.native_workflow.module` 改到 `features` 下。同步修改配置引用，移除手填的 `core.values.api_url`，保留提示词引用。只移动 [清单](../scripts/migrate-distributed-configuration/definitions.rs) 中仍在根文件的九个 ID，按根文件顺序追加到对应包，不按名称或运行 Suite 判断。遇到键值冲突、重号、缺少目标包或损坏文件，停止并人工核对来源。不要用默认定义覆盖用户数据。
4. 将预览输出的 `revision` 保存到 `$revision`。运行下列命令应用并复查。计划变化时须重新预览。确认再次预览显示无需变更，核对原 ID、数量、分组、选择、提示词和未迁移的本机覆盖。不要将迁移后的配置交给仍使用旧键的服务。

   ```powershell
   $revision = Read-Host '输入核对过的 revision'
   & $tool @paths --apply $revision --confirm-stopped
   & $tool @paths
   ```

5. 核对后按新版 `herdr-bot.toml` 的 `local_file` 部署已迁移的本机配置。默认文件名为 `config.toml`，旧源码版的 `config.local.toml` 在部署时改名，不要改动回退副本中的文件名。变动的定义按原位置部署，保留新版产品主配置及根声明。手工核对旧主配置中的本机定制。仍有 `core.herdr` 的部署先显式设置 `core.agent_host`；仍有 `core.chat.pi-durable.node` 的部署把命令移到本机 `core.node`，避免与新版共享值重复。升级不会把新安装包的 Suite 声明写进已有包。需要时先比较再按需合并。
6. 回退副本时保持停服，执行 `& $tool @paths --restore $revision --confirm-stopped`。清单标记的新增文件会被移除，原文件按备份字节还原。核对原版本及其配套文件后再恢复旧服务。迁移不保证多文件事务。若中断，先核对备份和现场；备份或目标已被改动时拒绝覆盖，另用停服前的完整备份人工恢复。重新演练请用新副本和新备份目录。

### 从集中清单迁移 Suite 包

此步骤只适用于已有单宿主 `suites.json` 和按选项分文件的 `mcp/`、`lsp/`、`dap/`。全新部署直接使用随仓交付的 [Suite 包](../meta-data/suites)。新版本不会在启动时转换或加载旧清单。

1. 停止目标部署的后端和其他定义写入者。另行备份配置和定义。先确认实际数据目录，不要把仓库默认定义覆盖到自定义部署。
2. 确认旧清单和现有资源目录都在同一 `meta-data` 目录下。自定义分散布局须先在离线副本中整理为此结构，核对相对路径。目标 `suites/` 与 `suites-backup/` 都不能已存在，即使为空。不要把新版本随附的 `suites/` 预先放到这里。
3. 在新版本仓库根执行 `node scripts/migrate-suites.mjs <meta-data-directory>`。参数是含旧清单的目录，不是清单文件、目标目录或配置文件。例如：

   `node scripts/migrate-suites.mjs "D:/my deployment/meta-data"`

4. 核对 `suites-backup/` 中的旧 `suites.json` 和所有原有资源目录的完整副本。脚本先备份，再发布 `suites/<id>/`，移除原清单和旧资源目录顶层的选项 JSON 文件，其他文件和子目录留在原处。备份可能含敏感配置，不随包分发。
5. 修改服务 TOML。移除 `[suites]` 下的 `definition_file`、`mcp_directory`、`lsp_directory` 和 `dap_directory`、`generated_directory`。交付配置使用：

   ```toml
   [suites]
   directory = '${core.roots.meta_data}/suites'
   ```

6. 核对 ID 和路径后启动后端。在 **suite** 核对各包，按需点 **检查配置**。用原 Task 发起 Chat，再从历史 Resume，确认宿主实际加载的配置。已有进程不热更新。

脚本保留 Suite ID，去掉系统附加的宿主名称后缀，把 OMP 技能来源改为路径数组，将每项原生配置写入选用它的各个包。脚本会调整技能、扩展、模板、适用的 `cwd` 和以 `./` 或 `../` 开头的命令路径，保留未解析的配置变量。请核对其他相对命令和参数，尤其是引用包外文件的路径。它不安装依赖，也不改写 Task、Chat 历史、认证或旧运行产物。迁移后各包独立维护，不再联动修改。

脚本不覆盖冲突目标。遇到非法 ID、重复项、链接、缺失或损坏的引用时保持停服，核对错误和已写入的目录。先保全现场并修复离线副本，确认两个目标都不存在后再转换。不要把重跑当作回滚。更早的多宿主数据须先[拆成单宿主定义](#从多宿主-suite-一次性切换)。

### 复制一个 Suite 到另一台机器

先审查扩展、脚本、服务命令及 `env`、`headers`、URL 中的敏感值。只复制选定的 `<id>/` 到目标的 `[suites].directory` 下，不覆盖已有同名目录。保留目录名才能沿用已有引用。若要独立副本，复制时换用未占用的 ID。

在目标机准备外部依赖，按[包格式与路径规则](../meta-data/docs/usage.md#suite-管理与权威定义)核对相对路径和本机配置键。刷新可发现包和随包 Task，读取新增声明并补齐本机键则须重启。新建 Task 进入根文件，改动已有 Task 只写回原来源。删除 Suite 前核对预览中的包内 Task 和包外引用。确认会删除包内受管文件，保留外部引用、本机值和历史。不要复制认证、缓存或备份。配置检查不验证技能成员、依赖或服务连接，实际结果以宿主为准。

### OMP Suite 调试器（DAP）

#### Windows Rust / CodeLLDB 安装与使用

1. 从 [CodeLLDB v1.12.3 发布页](https://github.com/vadimcn/codelldb/releases/tag/v1.12.3) 下载完整 `codelldb-win32-x64.vsix`，不是 bootstrap 包。按 ZIP 解压，保留整个 `extension` 目录及其 LLDB、DLL 和脚本，不要只复制 exe。
2. 在本机配置 `[features.suite.dap]` 中设置 `codelldb = 'E:/实际解压目录'`，使 `${features.suite.dap.codelldb}/extension/adapter/codelldb.exe` 指向真实程序。启动补缺只添加配置项，不安装工具。修改配置后重启服务。
3. 打开 `code-implementation-omp`，核对包内的 [dap.json](../meta-data/suites/code-implementation-omp/dap.json)。其他 OMP Suite 可将其中的 `adapters.codelldb` 合并到自己的 `dap.json` 并保存。用所选 Suite 发起新的 Chat。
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

包内定义使用 `command: "scrapling-mcp"`，不依赖源码目录、根路径配置或 exe 绝对路径。运行 herdr-bot 与 Pi 的进程必须能通过 PATH 找到 uv 的工具入口目录；可用 `uv tool dir --bin` 查看。安装不代表已有服务进程已获得更新后的 PATH。

更新前结束使用 Scrapling 的 Chat，再执行：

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

重新发起选择该 Suite 的 Task。uv 管理包环境，浏览器使用安装器的默认存储位置；启动 Chat 不自动安装或升级。官方说明见 [Scrapling MCP](https://scrapling.readthedocs.io/en/latest/ai/mcp-server.html)。

### 从多宿主 Suite 一次性切换

以下是更早版本的前置转换，不能直接对多宿主定义运行包迁移脚本。先停止全部后端写入，备份原有 Suite 与 Task 定义，在离线副本中操作：

1. 按旧 `agents` 将每个 Suite 拆为单 harness 实体。为拆分后的 Suite 分配全局唯一 ID，可使用 `-omp`／`-pi` 后缀区分，但不强制；已有单宿主 Suite 无需改名。先检查新 ID 冲突。
2. 提取旧 `skills[宿主]`、`extensions[宿主]` 为数组，保留原路径语义；独立复制 MCP 选择。OMP 保留 `lsp`；Pi 保留 `prompts`，将 `pi.codemode` 提升为顶层 `codemode`。移除旧 `agents`、资源宿主映射、嵌套 `pi` 及另一宿主的专属字段。不要把 Pi 单技能目录当成 OMP 集合目录。
3. 按每个 Task 原有 agent 与旧 Suite ID 精确映射新 Suite ID，保持 Task ID、agent、名称、类型、模型、初始技能与提示词原样。对无效引用或冲突先明确修复，不猜测映射。
4. 检查其他持久数据是否存在仍被执行逻辑解析的 Suite 引用。此迁移时期的旧 Chat 历史仅关联来源 Task，无需改写；旧委派预览的冻结事实、聊天正文、提示词及已有启动产物不是当前配置，不做全文替换。没有发起选项记录的旧 Chat 恢复读取来源 Task 的最新环境；新 Chat 保存的 Suite 选择值则是需要保留的独立引用。
5. 核对旧清单已按单宿主格式保存，MCP、LSP、DAP 已按选项 ID 分文件。继续[从集中清单迁移 Suite 包](#从集中清单迁移-suite-包)，不要直接启动新版本。

更早的 `extensionOptions` ID 必须先按其真实来源解析为入口文件／目录，不能猜测或丢弃。Pi 扩展必须是具体源文件；普通相对路径以 Suite 声明文件为基准。已属于固定环境的 `connect-bot` 不重复加入 Suite。

定义管理与引用验收沿用上节隔离入口；测试本身不授权修改其他部署。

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

- **H1 正常交接。** 分别派发 `create_blank` 与 `save_bot`，核对派发回执、当前 execution、真实通知、`collect` 和管理者原生读取的 `baseline`／`handoff`、`saved`／`handoff`。通知与读回分别取证，不以 `collect` 冒充收到消息。两脚本均无 Chat 或 Tab；成功报告不自动完成，仍须管理者显式 `complete`。完整读回 Bot、真实 revision、未变目标和完成记录。由用户判断管理者是否准确解释派发、报告和交接。
- **H2 部分保存与重跑。** 在另一个独占 Run 用本例拥有的 `handoff.json` 碰撞造成保存后的材料失败。核对真实 `canComplete:false`、可读的 `saved`、已变 revision、`write`／`readBack` 成功与 `complete` 拒绝；不得自动失败、重跑、回滚或刷新 baseline。只解除本例碰撞，经管理者显式 `fail` 和用户确认 `retry`。新 execution 使用原 baseline 时须报 `revision-conflict`，即使四段正文相同；旧报告和输出不授予新执行完成资格。确需继续时另取授权建立有效基线，保留原错误、新旧 execution 和原始文件。由用户判断管理者是否正确解释部分效果及重跑边界。

保留实际身份、授权、原生工具结果和通知、公开完整配置与 revision、原始材料字节和真实绑定、当前与旧执行事实、拒绝和完成记录。记录实际观察窗口，区分业务失败与清理错误；缺真实授权或证据保持未验证。
