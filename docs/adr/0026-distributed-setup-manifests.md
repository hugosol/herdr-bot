# 分散声明配置依赖，首次全量编译，持续检测，按需修复

- 状态：accepted（部分由 [ADR 0027：分布式配置与随包 Task](0027-distributed-configuration.md) 取代，尚未实施）
- 日期：2026-12-18
- 术语：[依赖声明、本机配置需求、配置编译](../../GLOSSARY.md#主界面与外部系统)
- 相关决定：[ADR 0017：本机配置与启动快照](0017-portable-zones-and-prompt-dictionary.md)、[ADR 0024：Suite 独立分享](0024-portable-suite-packages.md)、[ADR 0016：文件协调](0016-unified-file-persistence.md)、[ADR 0025：定义与运行数据](0025-sqlite-runtime-data.md)

> 首版分布式配置以 [ADR 0027](0027-distributed-configuration.md) 为准。下文的必备清单、独立功能目录、带类型的声明语法、按摘要增量编译、交互式冲突处理及首次引导方案不再作为首版契约。Suite 作者按需手建配置声明；环境检测改按 [ADR 0028](0028-environment-checks.md) 实施，安装知识和 Agent 修复仍是独立议题。下文的 `core.node` 等键名是历史示例。能力分类和启动条件见 [ADR 0029](0029-capability-scope-and-startup-requirements.md)，现行声明和 Node.js 入口见 [ADR 0030](0030-unified-dependency-declarations.md)。

**决定：由功能作者声明需要什么，由使用者决定在本机如何满足它。** herdr-bot 在运行时汇总各处的 `setup.toml`，按完整配置键生成本机配置需求。首次覆盖全部已发现的功能和 Suite，之后只对新增或变更的声明重新处理赋值与冲突。配置检测和环境检测独立于编译，缺口提前可见，是否阻塞某次操作由调用方决定。

本文记录目标契约，不是当前版本的安装说明。标为「建议」「候选」的内容是实现起点，不代表已发布的语法或已经选定的存储、界面和接口。当前部署仍遵循[安装指引](../GETTING-STARTED.md)和[使用说明](../usage.md)。

## 1. 为什么做这个决定

源码版目前把 `config.example.toml` 复制为 Git 忽略的 `config.local.toml`。公共样例、本机副本和可独立演进的 Suite 容易失去同步。例如 [OMP 代码探索 Suite](../../meta-data/suites/codebase-exploration-omp/suite.json) 引用了 `features.suite.skills.zephinel`，但样例没有这个键。新用户既不知道要填哪些项，也难以判断暂时不用的功能能否跳过。升级后，重新复制样例又可能损坏本机设置。

集中维护一份更长的样例或统一软件目录不能解决独立发布问题。其他人只复制一个 Suite 包时，也应带走它的需求和作者愿意提供的安装经验。反过来，两个 Suite 引用同一个工具时，接收者不应为每个包重复填写路径。

借鉴 Cargo 的是**各自声明、集中解析**，不是包下载、版本求解或构建过程。用户可以在下载 EXE 后才添加 Suite；不要求安装 Rust、执行 Cargo 或重编译 herdr-bot。这里的「编译」指从声明得到配置计划并处理本机赋值，不是编译程序，也不是安装工具。

## 2. 谁负责什么

| 载体或参与者 | 负责 | 不负责 |
| --- | --- | --- |
| `setup.toml` | 声明配置键、类型、可生成的值、必要资源和命令 | 安装过程、用户机器上的实际值、业务启用策略 |
| 同目录 `setup.md` | 可选，供人或 Agent 阅读；链接、一句话或完整说明都可以 | 不要求格式，不由 Rust 解析、执行或用来判断就绪 |
| Setup 模块 | 解析、去重、形成配置计划，提供配置与环境检查结果 | 不认识 Suite、Task、MCP 等业务语义；不安装软件、选择模型或派发 Agent |
| 声明的调用方 | 提供来源身份与位置；决定本次操作适用哪些要求、何时提示或阻止 | 不另建一份同内容的配置字段目录 |
| `herdr-bot.toml` | 服务共享设置、运行布局及 `local_file` 的位置 | 不是所有第三方依赖的注册表 |
| 本机 TOML | 用户确认或编译生成的实际配置；两版默认文件名已由 [ADR 0027](0027-distributed-configuration.md) 统一为 `config.toml` | 不分享、不由升级包覆盖，不保存安装成功标记或模型密钥 |
| Config 入口 | 展示全部需求、来源、缺口与当前运行快照 | 不把计划值当成已生效值；不因此开放任意远程写文件能力 |
| 用户或 Setup Agent | 选择要修复的缺口，定位、安装、构建或填写路径，再请求检查 | 不以自己的完成报告替代检测结果 |

不新增 `pre-config.toml`、全局手工维护的 `setup.toml`、汇总配置副本或 `setup.lock`。根目录的声明只描述产品自身。汇总结果可由原始声明重建，保存在内存中并提供给界面。本机值和编译记录有各自的持久化职责。

## 3. 发现与独立发布

| 建议布局 | 来源及适用范围 |
| --- | --- |
| `setup.toml`、可选 `setup.md` | 系统自身的基础能力。以选定的服务部署位置为准，不依赖启动进程的工作目录。 |
| `features/<功能名>/setup.toml`、可选 `setup.md` | 例如 `omp`、`script-bot`、`zone-creation`、`pi-durable`。目录表达归属，调用方选择使用时机。 |
| `<suites.directory>/<suite-id>/setup.toml`、可选 `setup.md` | 各 Suite 自包含；默认位于 `meta-data/suites/`，也尊重部署者指定的目录。 |

由产品、功能、Suite 各自的发现入口提供声明，不遍历用户磁盘或任意工作树寻找同名文件。来源身份要能区分系统、功能和不同包，例如 `system`、`feature:omp`、`suite:rust-omp`；它不是配置去重键。**不在文件内写 `features`、`required`、`requires` 或安装顺序。** 使用 OMP 时可同时要求终端接入与 OMP 的条件；脚本型 Bot 只为自己要求 Bun。两者都用 Bun 不代表前者必须先安装后者。

- 创建 Suite 时一并生成 `setup.toml`。无需额外依赖时只有 `version = 1`。首版由作者手动编辑，不做公共声明库、自动复制或智能生成表单。
- 声明不依赖解析 `suite.json`、`mcp.json`、`lsp.json`、`dap.json`。只给编译器 `setup.toml` 也能得到该包的本机需求。不能通过引用另一个 Suite 的声明来省略自己的声明。
- **编译独立，创作时校验一致性。** Suite 编辑器可复用已有的路径字段规则，指出实际使用却未声明的本机键；不从任意 JSON 文本反推安装知识。保留 `${cwd}` 可选技能、宿主原生变量、参数、URL 和环境变量各自的语义。仅改变 MCP 参数不应触发配置重新赋值。
- [ADR 0024](0024-portable-suite-packages.md) 的独立包、宿主负责加载、检查不执行第三方程序等原则不变。扩展的是包文件范围：新包增加必需声明与可选说明。新增、编辑、复制、发布、删除、冲突检查都要考虑这两份文件，不删除作者的其他文件。旧包缺声明与作者明确声明无依赖不是同一状态。

## 4. 声明格式

### 4.1 已确定的最小结构

使用 UTF-8 TOML。`version` 为声明格式版本，不是软件版本。配置表按完整键名索引，**键中的点要加引号**。在目标本机配置中则按原有 TOML 层级写入，不把整串键名写成单个顶层属性。

| 位置 | 形式 | 语义 |
| --- | --- | --- |
| `version` | 必填整数，首版为 `1` | 未知版本报告不支持，不猜测含义。 |
| `config` | 可省略的表 | 每个成员对应一个本机配置需求；没有独立依赖 ID。 |
| `config."完整键".type` | 必填字符串 | 值的语义类型，不是软件分类或包管理器名称。 |
| `config."完整键".value` | 可省略，须符合其类型 | 有值：首次生成使用该值或表达式。省略：先复用已有值，否则等待本机填写。不是空字符串，也不是 `{ from = "local" }`。 |
| `config."完整键".contains` | 可省略的相对路径字符串数组 | 目录中该声明者需要的文件或子目录；不带安装指令。各声明者分别保留。 |
| `environment.commands` | 可省略的字符串数组 | 服务进程环境应能找到的裸命令；不生成 TOML 路径键，也不执行命令。 |

不提供 `default`、`fixed`、`name`、`source`、`description`、`artifact`、`filename`、`target`、`dependencies`、脚本字段或其他安装元数据。**哪怕只有一条官方链接，也放在 `setup.md`。** 不因文档缺失而警告或阻止编译；只改文档不触发赋值冲突。没有依赖的完整声明如下：

```toml
version = 1
```

`value` 是配置生成输入，不是要求用户永远保持该字面值的断言。`false`、`0` 和空数组不是省略；是否允许这些实际值由对应类型和业务规则判断。声明文件不是新的运行时覆盖层，不得以未确认的第三方声明替换有效配置。

### 4.2 类型清单与边界

类型分三层：声明可写的 `type`、TOML 存储形式、业务字段的有效性。后两层不能混为一谈。例如 `listen_addr` 和 `toolkit` 都以字符串保存，但前者不是路径。以下是开发时的类型清单；**不等于要求首版开放所有 TOML 类型**。

| 声明类型 | TOML 值 | 应检查什么 | 例子 |
| --- | --- | --- | --- |
| `directory` | 字符串 | 路径或根引用解析为目录；逐一检查本来源的 `contains`。区分不存在、不是目录、不可访问。 | `core.chat.toolkit`、`features.suite.dap.codelldb` |
| `file` | 字符串 | 解析为具体文件，不接受同名目录。是否能作为命令运行由使用方进一步判断。 | `core.chat.pi-durable.auth_file` 的路径、`native_workflow.module`、LSP 启动文件 |
| `executable` | 字符串 | 裸名称走命令查找；显式路径或路径引用按原有规则解析，检查执行入口。不以实际启动程序作探测。 | `core.node`、宿主可执行入口 |
| `string` | 字符串 | 一般文字；地址、代理协议、允许的选项等交给现有字段校验。 | `core.server.listen_addr`、`core.agent_host.active`、`workspace_name`、`core.values.api_url` |
| 环境命令 | `environment.commands` 的成员 | 按服务环境检索命令。没有可填配置键，不能写 `type = "command"` 代替。 | `bun`、`git`、`omp`、`rust-analyzer`、`actionbook-mcp` |

前三种是路径相关核心类型；建议首版同时支持 `string` 以覆盖系统自身的非路径值。`contains` 仅用于 `directory`，元素相对于**所填目录**而非 Suite 或进程目录；禁止绝对路径、盘符前缀和向上逃逸。`contains` 检查存在的入口，不承诺递归内容、版本、联网、执行权限或 MCP 连接可用。

| 后续可能需要的值或约束 | 建议处理方式，不是现行 v1 语法 |
| --- | --- |
| 布尔、整数、浮点 | 需要时增加 `boolean`、`integer`、`float`，使用原生 TOML 标量，不把 `false` 写成字符串。只接受有限浮点数；正整数、范围、单位沿用业务校验。 |
| 枚举、URL、监听地址、端口、时长、版本 | 优先用字符串或整数加产品已有解析器；例如 `direct/app/tui`、HTTP 代理、秒数、`semver::Version`。不为每个业务字段发明新的通用类型。 |
| 数组、表、内联表、表数组 | 现有配置可能包含这些结构。优先声明可独立填写的叶子；整值生成与合并规则明确前不开放通用 `array`、`table`。不可在同一处同时声明整表与子键。 |
| 日期时间、空值、敏感凭据 | 目前不需要日期时间；`core.values` 也不接受 TOML 日期时间。TOML 没有 `null`，待填用省略表达。API Key、OAuth token 不是配置类型；只能描述认证文件位置。 |
| 可创建目录、输出文件、可选路径 | 不是所有不存在的路径都代表缺依赖。运行数据根等由产品创建的输出不应当成预装目录；先由调用方处理生命周期。普通可选功能通过来源划分，不给每个字段增加 `optional`。 |
| 环境变量、服务连通性、浏览器配对、工具版本 | 不是 `commands` 检查的承诺。特殊准备方法写在 `setup.md`；若确有机器校验需要，再独立设计，不能暗中执行声明里的脚本。 |

声明不扩展服务端配置语法。允许动态路径根的组和独立字段以 [配置键转换](../../backend/src/config/keys.rs) 为准，例如 `core.roots`、`core.chat.agents`、`features.suite.{skills,mcp,lsp,dap,extensions,repositories}`。`core.*` 并非任意键均合法；未知业务键、已退役配置、类型错误仍要报告。`core.node` 和旧 `core.chat.pi-durable.node` 不得因为编译而同时生成。

### 4.3 从声明到本机值

下面是一个自包含的声明示例，演示写法而非完整产品清单：

```toml
version = 1

[config."core.node"]
type = "executable"
value = "node"

[config."core.roots.project"]
type = "directory"
value = "."

[config."core.roots.meta_data"]
type = "directory"
value = "${core.roots.project}/meta-data"

[config."core.server.listen_addr"]
type = "string"
value = "127.0.0.1:18787"

[config."features.suite.mcp.codebase_memory_mcp"]
type = "directory"
contains = ["codebase-memory-mcp.exe"]

[environment]
commands = ["rust-analyzer"]
```

假设没有既有赋值，下面是一种建议的生成结果。待填项可以写成注释，也可以仅由需求清单展示；**不能写一个会被运行时解释为真实路径的空值或假路径**。注释不是缺口的权威来源。

```toml
[core]
node = "node"

[core.roots]
project = "."
meta_data = "${core.roots.project}/meta-data"

[core.server]
listen_addr = "127.0.0.1:18787"

[features.suite.mcp]
# 待填写：codebase_memory_mcp
```

保留路径表达式原文。普通相对路径以**最终声明该键的运行配置文件**所在目录为基准，不以 `setup.toml`、当前 zone 或启动目录为基准。复用[路径根解析](../../backend/src/paths.rs)：只在路径开头引用一个根，可跟 `/relative`；不引入任意字符串模板、Shell 展开或环境变量求值。缺根、非法表达式、循环引用分别指出；缺少可补填的根时先提示根，不生成伪造的绝对路径。声明中引用其他根时，独立包也要交代它需要的根，不假设另一个可选 Suite 必定存在。

## 5. 合并、冲突与增量编译

### 5.1 合并的单位是键，检查的单位是来源

同一完整键在本机文件中只赋值一次。编译器保留全部来源、各自要求及说明位置。输入枚举顺序不得决定最终配置。命令可按相同查找条件合并探测，再把结果分发给各使用者。

| 输入 | 处理 |
| --- | --- |
| 同键同类型，都没有 `value` | 共用已有本机值；否则合成一个待填项，列出所有使用者。 |
| 同键同类型，有一个具体赋值，其余省略或相同 | 没有本机值时只生成一次；省略表示需要值，不是另一个互相冲突的值。 |
| 同键同类型，`contains` 不同 | 不构成赋值冲突。可以共查相同路径，但按来源分别报告；不能把两个来源的全部要求强加给每个使用者。 |
| 同键不同具体赋值 | 显示键、来源及差异，要求显式解决，不采用先到、后到或系统优先。保留本机值、选择候选或填写兼容值是建议的交互。 |
| 同键类型不兼容、标量与子表占用冲突 | 拒绝错误合并，指出双方来源。改本机路径不能消除类型冲突，应修正声明。 |
| 已有值与新生成值不同 | 不静默覆盖。展示差异供本机用户确认；已处理的声明不因重启或日常编辑反复要求改回。 |
| 声明损坏或版本不支持 | 单独列出来源错误，不当成零依赖，也不使其他包从清单消失。 |

已有配置包括[共享设置与本机覆盖合并后的有效值](../../backend/src/config.rs)。复用共享值时不无故把它复制到本机文件并冻结。判断「有值」与「符合要求」是两件事：非空的错误路径仍报告无效，不擅自重新安装。声明间比较保留表达式语义，不因两条路径碰巧在本机指向同一目录就认为表达式等价。

### 5.2 处理时机与成功含义

1. **首次全量。** 找到系统、可选功能、所有已发现 Suite 的声明，解析、合并、对照现有值，形成一份可审阅的增量计划。首次就显示所有缺口，不等用户第一次发起 Chat。全量不等于自动安装、自动执行或批准第三方修改。
2. **处理赋值。** 复用已有值，提出新值与待填项，显式处理冲突。已确认的结果写入本机文件，原始声明不改。未解决部分保持可见，不报告整体成功。某可选功能的冲突不应阻止查看其他来源和修复无关功能。
3. **按文件记账。** 运行数据中记录稳定来源身份与上次成功处理的 `setup.toml` 内容摘要（SHA-256）。只在相应结果安全落盘或确认无需写入后更新；未解决冲突、写入失败不能标为成功。仍有待填路径可以完成编译。摘要不是软件版本、安装证明、签名或信任授权。
4. **后续增量。** 启动或刷新发现新增或内容改变的声明，重新处理它影响的键，合并时仍须看未变来源对同键的要求。不能只解析新文件就丢失旧约束。进程重启可重新读取所有声明以重建视图，不重放已确认写入。仅时间戳改变不算变更。
5. **删除或升级。** 删除 Suite 移除其需求、来源及记录，不删除本机键、文件或软件。升级后不再需要的键不自动清理。只改 `setup.md` 或本机 TOML 不触发声明重新编译。若本机文件被删，检测必须显示缺口，允许重新生成；不能凭成功摘要认为配置仍在。
6. **持续检测。** 每次检查根据当前配置和环境重新判断，不读取 `installed = true` 一类历史结论。初次、启动、声明刷新、手动复检和相应操作入口均可复用；不要求常驻轮询或热加载。写盘后可检查新文件，但当前服务仍使用启动快照，重启后才切换。

举例：A、B 共用一个键且给出不同生成值，用户选择本机值后记下两个来源的成功摘要。重启不再询问。新增无关键的 C 不应重开该冲突。B 的声明内容更新后，重新对照 A、B 与当前本机值；不自动改回 B 的新值。第一版按文件跟踪，不引入字段级合并历史。

### 5.3 写入与信任边界

- 本机文件的实际目标来自主配置的 `local_file`，以主文件所在目录解析。不要硬编码仓库根路径。隔离部署可以没有 `local_file`，不能擅自把第三方声明写进共享主配置。缺少已指定文件与现有文件损坏、权限不足是不同情况；后两者不得按空文件覆盖。
- **计划与写入分离。** 仅发布确认过的增量，保留用户内容、相对表达式、注释和无关键。处理相同表、点号键、内联表时不能简单拼接字符串。读取后文件若被其他人改动，应提示重读，不用旧计划覆盖。重复处理不能产生重复键或不断追加待填注释。
- 按 ADR 0016 通过统一文件入口协调持久文件，先验证再条件发布。文件发布与编译记录不是跨介质事务；若写入已成功而记录失败，报告部分结果，下次基于磁盘重新对照。按 ADR 0025 将编译摘要归为本实例运行数据，不放在可分享的 Suite 或 Git 中；具体介质待定。
- 下载的声明、说明和原生配置均是外部输入。检查阶段不执行命令、不安装、不联网、不读取凭据内容；限制声明可写键和检查路径，尤其不能凭第三方赋值静默替换执行入口、监听地址、数据根或 `local_file`。对新来源的批准策略须在开放写入前落实。静态检查、应用配置、请 Agent 修复是不同动作。

## 6. 用真实依赖检验设计

### 6.1 同键不同资源：两个 UI Suite

[Impeccable](../../meta-data/suites/impeccable-omp/suite.json) 和 [Taste Skill](../../meta-data/suites/taste-skill-omp/suite.json) 分别在自己的 `setup.toml` 声明同一父目录。以下为两份独立的最小示例：

```toml
version = 1

[config."features.suite.skills.ui_skills"]
type = "directory"
contains = ["impeccable/.omp/skills/impeccable/SKILL.md"]
```

```toml
version = 1

[config."features.suite.skills.ui_skills"]
type = "directory"
contains = ["taste-skill/skills/taste-skill/SKILL.md"]
```

第一次只填一次父目录。只有 Impeccable 时，A 此项通过，B 指出缺少自己的资源，不要求重填同一个路径。各包的 `setup.md` 可指向不同仓库。来源不同既不造成配置冲突，也不意味着两个资源可以互相替代。

### 6.2 同仓库不同构建：Rust Suite

以下示例展示 [Rust Suite](../../meta-data/suites/rust-omp/suite.json) 如何声明工具、派生目录和生成资源，不代替该包的全部运行定义。

```toml
version = 1

[config."core.chat.toolkit"]
type = "directory"
contains = ["rust-suite/omp.ts", "rust-suite/generated/skills", "entrypoints/omp-auto/codebase-tools.ts"]

[config."features.suite.skills.matt_pocock"]
type = "directory"

[config."features.suite.skills.matt_pocock_skills"]
type = "directory"
value = "${features.suite.skills.matt_pocock}/skills"
contains = ["engineering/grill-with-docs", "productivity/grilling", "engineering/domain-modeling", "engineering/improve-codebase-architecture", "engineering/codebase-design"]

[config."features.suite.mcp.codebase_memory_mcp"]
type = "directory"
contains = ["codebase-memory-mcp.exe"]

[config."features.suite.dap.codelldb"]
type = "directory"
contains = ["extension/adapter/codelldb.exe"]

[environment]
commands = ["rust-analyzer", "actionbook-mcp"]
```

`core.chat.toolkit` 同时被普通终端对话和 [pstack](../../meta-data/suites/pstack-grilling-suite-omp/suite.json) 使用。普通对话需要接入入口，Rust 与 pstack 各自检查生成目录，不共用「已准备」标记。`bun run rust:build`、`bun run pstack:build` 等步骤属于说明，不生成安装脚本。`${cwd}/.omp/rust-skills` 仍是发起时按工作目录判断的可选技能源，不是本机缺失配置。

### 6.3 特殊准备：ok-use

```toml
version = 1

[config."features.suite.repositories.ok_use"]
type = "directory"
contains = [".venv/Scripts/python.exe", ".build/skills/ok-use/SKILL.md"]
```

[原生 MCP](../../meta-data/suites/ok-use-pi/mcp.json) 需要仓库内解释器，[技能来源](../../meta-data/suites/ok-use-pi/suite.json) 需要生成后的技能。只克隆仓库或全局安装同名工具不满足这两个条件。如何生成技能、为何不要套用会修改其他客户端的安装流程，可由作者写进包内 `setup.md`；没有文档时也能定位具体缺口，但不承诺 Agent 能推断出未公开的构建步骤。

### 6.4 其他声明的归类

| 场景 | 机器检查 | 说明或调用方负责 |
| --- | --- | --- |
| [代码探索 MCP](../../meta-data/suites/codebase-exploration-omp/mcp.json) | 目录包含 `codebase-memory-mcp.exe` | 多包共用目录；Windows x64 选择 ZIP 而非 MCPB。 |
| [CodeLLDB](../../meta-data/suites/code-implementation-omp/dap.json) | 解压根含 `extension/adapter/codelldb.exe` | 保留完整 VSIX 内容，不只复制 exe。 |
| [Browse](../../meta-data/suites/browse-pi/mcp.json) 与 [Scrapling](../../meta-data/suites/scrapling-pi/mcp.json) | 前者为包含 `browse.exe` 的目录，后者为 `scrapling-mcp` 命令 | npm 或 uv 的安装方式、浏览器准备与配对。 |
| [语言服务器](../../meta-data/suites/code-implementation-omp/lsp.json) | JDTLS、Pyright、TypeScript 填具体启动入口；Rust 查 `rust-analyzer` | 配套 JDK、Python、TypeScript 和版本条件。 |
| [Modern Web Guidance](../../meta-data/suites/modern-web-guidance-omp/suite.json) | 仓库根含 `dist/skills-cli/skills/modern-web-guidance` | 克隆后还需构建。 |
| 技能、扩展 | Wayfinder、Matt 等用根与派生目录；Zephinel 填技能集合目录；`pi_extensions` 是包含 `pi-web-access/index.ts` 的父目录 | 不把仓库根、子目录和父目录混为一谈。 |
| 本机业务资源 | zone 创建父目录、脚本工作目录、临时目录、Pi/OMP 数据目录 | 允许没有下载地址；用户选择路径，不猜测作者的个人目录。 |

## 7. 从缺口到引导

### 首次使用和分层就绪

全量编译回答「所有已知功能还缺什么」，就绪判断回答「现在这一步能不能做」。两者不能用同一个 `ready` 布尔值代替。

| 状态示例 | 用户应看到什么 |
| --- | --- |
| 环境和配置均缺 | 仍能进入最小引导，列出两类缺口，先说明阻塞自举的条件。 |
| 工具已在本机，配置未填 | 显示需要填写的键与资源位置，优先复用现有安装，不要求重装。 |
| 已填写但资源缺失 | 显示解析后的目标和缺失子项，区分安装、构建、错误目录与权限问题。 |
| 自举条件满足、可选功能未就绪 | 可以发起环境配置助手；不强迫补齐全部可选依赖。 |
| 磁盘已改，服务仍用旧值 | 显示待重启，不把新文件内容伪装成当前生效值。 |

最低引导不能依赖尚未准备好的完整应用。当前[服务入口](../../backend/src/main.rs) 在监听前加载配置和 Task 选项目录，[配置加载](../../backend/src/config.rs) 会读取显式指定的本机文件并解析操作路径，[Task 选项目录](../../backend/src/tasks/catalog.rs) 也会解析扩展路径。现有共享配置中 `core.operations.streaming`、`core.roots.zone_parent` 和固定扩展路径可能先于引导报错。不能只在主页面加一个按钮或把全部运行字段改为 `Option`。

建议先从可信的主配置和部署布局定位本机文件、基础页面、系统及功能声明、Suite 根目录。根尚不能解析时要报告「该范围未发现完整」，不把它算成没有依赖；根补齐后重新发现。缺少初始配置、Node 或宿主条件时只开放最小本机引导；损坏的配置明确报错，不覆盖。按能力建立对应的严格运行配置，并将可选功能的路径解析推迟到相应的准备阶段。不要为了启动而造假路径、假宿主或对外放开控制能力。

### 展示与修复

- 在现有 [Config 页面](../../frontend/src/config/ConfigPanel.tsx) 区分「当前运行配置」「配置需求」「环境依赖」。支持按键、来源或功能查看。每项显示缺失原因、涉及哪些使用者、待处理的冲突、可用的说明位置和重新检查入口。无需把汇总视图再写成一份 TOML。
- 配置检查处理缺键、类型、表达式和引用；环境检查处理路径、`contains`、命令查找和访问失败。使用同一份结构化报告，不解析警告文案。缺根时提示根和受影响的引用，避免把同一项误报为多次安装失败。
- 沿用 [Suite 检查](../../backend/src/suites/assembly/check.rs) 的只读语义。资源检查与声明检查可以共用结果，但不替代宿主的装配、同名覆盖和禁用规则。静态通过不等于 MCP 已连接，更不等于目标工具已实际调用。真实宿主验收另行设计，不是首版编译的门槛。
- 用户可完全手动处理。选择协助时，复用类似 Retro 的入口，预选可编辑的普通 `task-setup`，用 `pi-durable` 裸连 Chat，不新增 Task 类型，不依赖待修复的 Suite 或初始 Skill。固定指示只描述职责，本次输入携带选定缺口、说明位置和目标范围，不写死个人路径。复用[现有 Task 发起能力](../../backend/src/pi_durable.rs)，结果回到 Orchestrate。
- `default/bot-playground` 是建议的初始 zone ID，不是所有 Task 的全局默认目录。复用有效绑定；不存在时由用户确认位置，通过[已有登记或创建能力](../../backend/src/zones/mod.rs)处理。遵守 [ADR 0007](0007-workspace-creation-explicit-parent-and-partial-failure.md)，不静默改绑。不要依赖需要 Bun 和已克隆仓库材料的 `register-zone` 脚本完成首次自举。
- Windows 发布版已打包 pi-durable，运行需要兼容 Node.js，不等于需要 npm；现有命令工具还需要可用 Bash，通常由 Git for Windows 提供。不要把 `bash` 不在 PATH 直接等同于执行环境不可用，宿主还有 Git Bash 查找规则。Bun、OMP、pi-pidgin 等按实际能力要求。源码构建依赖另计。
- 凭据文件沿用 `core.chat.pi-durable.auth_file`，可复用 Pi 或使用独立路径。引导首批目标为 DeepSeek API Key 和 Codex 订阅，不在声明中管理密钥、供应商协议或自定义模型。凭据操作留给本机用户与认证入口，不经 Chat 收集。Agent 不读写凭据是操作约定，不是安全隔离：现有工具以服务账户权限执行，zone 不是沙箱。安装、执行第三方代码和覆盖配置前需要确认。

## 8. Rust 实现建议

先在后端内部建立与 `suites` 平级的 `setup` 模块。调用方传入带来源的声明、当前配置和检查上下文，拿到计划与诊断；只有显式应用计划才写文件。解析、合并应能在没有磁盘、Web、Agent 和宿主的情况下测试。可按 `manifest`、`compiler`、`config_check`、`environment_check` 分工，不要求四个公开接口或独立 crate。

### 类型和状态

下列名称是建模建议，不是已经存在的 Rust API：

| 类型 | 表达的事实 |
| --- | --- |
| `Origin`、`ConfigKey`、`CommandName` | 分开来源身份、完整配置键、裸命令名；用 `struct` 或 newtype 避免混用。Setup 不需要枚举所有产品功能。 |
| `RawManifest` → `Manifest` | 反序列化后验证版本、键、类型、字段组合和相对路径。只有合法声明进入合并；错误仍附带来源。 |
| `Requirement` | 用 `enum` 表示目录、文件、可执行入口、普通值。把子路径集合限定在目录变体。生成值用 `Option<T>`，不以空串表示 `None`。 |
| `CompiledKey`、`Contribution` | 每键一份赋值决议，保留各来源的检测要求。区分复用、生成、待填、冲突；不是一串可能互相矛盾的布尔值。 |
| `Plan`、`Applied` | 前者是基于读取版本的拟议变更，后者才表示已应用的事实；不能依靠内存类型代替落盘时重新检查版本。 |
| `Issue`、`Report` | 用枚举区分声明格式错误、赋值冲突、缺键、类型不符、根缺失或循环、缺文件或目录、缺命令、不可访问、未检查和待重启。报告保留键、来源、目标和原因，按使用者投影。 |

### 语言、标准库和现有 crate

以 [后端依赖清单](../../backend/Cargo.toml) 为准，首版优先复用现有机制。

| 机制 | 在本设计中的用途与限制 |
| --- | --- |
| `serde` 的 `Deserialize`、`Serialize`、`#[serde(deny_unknown_fields)]`、`#[serde(default)]` | 严格读取结构，缺省集合为空。`default` 在这里是反序列化属性，不是声明中的赋值字段。`#[serde(tag = "type")]` 可将语义类型映射到枚举。避免借 `flatten` 绕过严格字段校验。 |
| `toml`、`toml::Value`、`TryFrom`、`FromStr` | 解析时保留 TOML 类型，随后收紧为领域类型。完整键名与目的文件中的表路径要显式转换，不能把点号拼接当成安全序列化。保留注释与格式时可评估 `toml_edit`；它不是当前后端的直接依赖。 |
| `BTreeMap::entry`、`BTreeSet`、迭代器和模式匹配 | 确定性地按键汇总、去重命令与检查项；保留各来源关联。排序只为稳定显示，不赋予覆盖优先级。 |
| `Option`、`Result`、`?`、自定义错误枚举 | 合法缺省、可恢复缺口与无法完成的 I/O 分开。收集多个独立问题，不因第一个缺失命令中断全部检查。`serde_path_to_error` 定位字段，`anyhow::Context` 补充内部上下文；对外不透传含密钥的原始值。 |
| `Path`、`PathBuf`、`OsStr`、`Component`、`std::env::split_paths`、`#[cfg(windows)]` | 复用现有根引用、文件入口和命令查找，正确区分 Windows 盘符、路径分隔、`PATHEXT` 和裸命令。路径拼接不是越界检查，沿用项目的链接和目录联接规则。 |
| `sha2::Sha256`、条件发布、`files` | 摘要按文件内容计算；参考 [Suite 文件版本检查](../../backend/src/suites/package.rs)。区分声明处理摘要与本机文件并发写入前提。不要用修改时间或不稳定的进程内哈希作持久身份。 |
| 借用与所有权、`Arc`、`tokio::task::spawn_blocking` | 一轮编译尽量借用输入，跨请求共享已构建的只读快照时再用 `Arc`。阻塞文件遍历不要占用异步工作线程；文件协调范围不得跨越用户确认、Agent 对话或外部安装。 |
| `serde_json`、Axum、现有运行数据模块 | 同一份脱敏报告可供 Config 和发起输入使用，不另做一套文案解析。若摘要进入已有 SQLite，按 ADR 0025 处理结构升级，不能为此无条件改变旧库。 |

不使用 Cargo Features、`build.rs` 或 `include_str!` 发现后来下载的声明；它们是构建期机制。固定资源可在发布时打包，但汇总必须发生在实际部署环境。首版不需要动态插件、通用检查器 trait、包管理器、安装脚本语言、全局软件目录、递归 Feature 图或自动执行 Markdown。

## 9. 分步实施与完成标准

| 顺序 | 可独立交付的结果 | 关键验证场景 |
| --- | --- | --- |
| 1. 声明和合并 | 无副作用的解析、校验、按键汇总、冲突和来源报告 | 仅版本号、未知版本或字段、缺值与空值、非法 `contains`、同键不同资源、不同顺序得到同一结果。 |
| 2. 两类检测 | 读取实际配置、路径及命令环境，现有 Suite 警告由结构化结果呈现 | 根引用与循环、未配置和已配置但不存在、文件与目录混淆、不可读、PATH 命令、同键一包通过另一包缺资源；不执行被检查程序。 |
| 3. 编译落盘 | 首次全量、按文件摘要增量、冲突确认、本机配置增量写入 | 重启幂等、用户改值、新增与删除 Suite、同内容升级、更新后冲突、并发编辑、写入或记账失败、清单可重建。 |
| 4. 产品与包接入 | 系统和功能声明、Suite 创建与手动维护、独立分享、最小引导启动 | 无外部依赖的新包、只复制单包、旧包缺声明、根稍后补齐、可选宿主或固定扩展未配置时仍能进入引导。 |
| 5. 可视化和手动闭环 | Config 展示首次全部缺口、来源与状态，填写后复检 | 不启动 Agent 也能完成配置；配置缺失、环境缺失、两者都缺、已齐备、待重启分别展示。 |
| 6. 智能协助 | 本机认证引导、普通 `task-setup`、按选定缺口提供上下文 | 复用有效 zone；没有 Bun、Pi CLI 或目标 Suite 时也能完成必要的自举；不把凭据放入报告。 |
| 7. 替换旧交付方式 | 初装、源码运行、升级和文档都不再需要复制样例 | 用一个全新安装目录和一个已有本机配置的目录分别验证；安装包包含所需声明和可选说明，升级不覆盖用户定义及本机文件。 |

首条贯通场景选 `codebase-memory-mcp`：两个独立 Suite 声明同一目录 → 首次展示一个待填键与两个使用者 → 用户或 Agent 在本机准备工具并赋值 → 两个来源各自重新检查 → 重启后运行配置使用新值。再用 UI Skills 验证部分满足，用 ok-use 验证仓库存在但产物缺失。不要为某个示例硬编码特殊安装器。

**移除样例是迁移的最后一步。** [发布脚本](../../scripts/release.mjs) 目前从 `config.example.toml` 构造发布版 `config.toml`，安装包与升级包的内容也不同。先迁移系统与内置功能、现有 Suite 清单和必要的安装知识，更新打包、交付检查、两份 README 及安装说明；确认首次生成、旧部署保留值和独立包导入均可行后，再删除样例和复制流程。不提前删除用户仍需要的文件，不向 Git 提交本机路径、凭据、生成副本或编译记录。

## 10. 有意保留的实施决策

- 冲突界面、待填项是否输出注释、显式重新生成入口、编译摘要存储介质和磁盘文件缺失后的人工恢复交互。不可改变「不静默覆盖、不虚报成功、重启不重复询问」的原则。
- 产品功能目录的最终打包位置、旧包缺声明的迁移方式、严格业务字段的首批类型范围、声明来源的写入授权和安全检查范围。先以实际使用场景为依据，不把候选字段提前做成兼容负担。
- 认证交互、模型可选范围、Agent 修复入口和真正的宿主调用验收独立细化。首版先把**看见缺口、准备资源、填写配置、重新检查**这条路走通；不把真实调用成功写成静态检测的结论。
