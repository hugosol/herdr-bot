# 分布式环境依赖与按需检测

- 状态：accepted（[ADR 0030](0030-unified-dependency-declarations.md) 取代下文的声明结构、命名限制、入口覆盖和 `probe` 字段。下文示例保留历史格式，按需检测与执行边界不变。）
- 日期：2026-12-20
- 术语：[环境声明、依赖入口、探测输出](../../GLOSSARY.md#主界面与外部系统)
- 调整 [ADR 0027](0027-distributed-configuration.md) 的声明格式和仅配置模式，取代 [ADR 0026](0026-distributed-setup-manifests.md) 的环境声明与持续检测方案。保留 [ADR 0024](0024-portable-suite-packages.md) 的 Suite 独立检查，不在装配或检查 Suite 时启动第三方程序。

**让功能作者声明可验证的依赖，检测和业务引用共用同一个依赖入口。** 单看本机配置无法知道 PATH 中应该有哪些命令，也不知道某个目录下需要哪个程序。分开维护两份入口又会出现检测通过、实际调用另一个程序的问题。

## 一份声明，两种职责

根和各 Suite 自带的 `setup.toml` 分为可选的 `config` 和 `environment` 两部分。不生成 `environment.toml`，不保存检测历史。原来的配置声明整体移入 `config`，只把该表内的内容按原规则补入本机 TOML；配置键与引用不增加前缀。没有额外环境声明的 Suite 仍然可用。

```toml
[config.features.suite.dap]
codelldb = "/*unset*/"

[environment]
dependencies = ["core.git"]

[environment.features.codelldb]
path = "${features.suite.dap.codelldb}/extension/adapter/codelldb.exe"

[environment.features.rust-analyzer]
probe = ["--version"]
expect_pattern = '^rust-analyzer'
```

[ADR 0029](0029-capability-scope-and-startup-requirements.md) 区分内置能力和扩展能力。只有产品可声明内置能力的 `core` 依赖，产品和 Suite 都可声明扩展能力的 `features` 依赖。是否为启动必需项不由分组决定。按完整环境依赖键合并相同声明，保留全部来源；不同定义报冲突，不取扫描顺序中的赢家。末段是命令名，不设别名。声明错误、缺少配置、找不到程序和执行失败分别报告，不牵连无关依赖。

根声明可让一个核心依赖引用其他核心依赖。Suite 的宿主决定其 `core.pi` 或 `core.omp` 依赖；命令字段直接引用的核心依赖也参与判断。按 [ADR 0029](0029-capability-scope-and-startup-requirements.md) 使用 `dependencies`，Suite 的额外要求写在 `environment.dependencies`。缺少定义、越权和循环是声明问题。缺少间接依赖不跳过上层探测。

## 同一入口

依次采用本机 `environment.<完整键>.path`、声明的 `path`、按命令名查找服务 PATH。指定路径必须指向同名程序，允许 Windows 可执行扩展名。指定无效时不退回其他入口。只允许本机覆盖位置，不允许覆盖参数、预期或依赖关系。

Suite 原生命令可写 `"command": "${environment.features.codelldb}"`。引用 `features` 必须在本包声明，即使另一个包有同名声明；引用 `core` 不必复述。普通配置表达式仍只替换配置，不自动加入探测，也不使用环境入口覆盖。环境声明可引用配置值，配置不能反向引用环境依赖。

Node.js 的入口来自 `environment.core.node`。升级时删除 `core.node` 和 `core.chat.pi-durable.node`，需要指定程序时在本机填写 `environment.core.node.path`。正常启动需要 Node.js，找不到或不支持所需运行能力时进入仅配置模式，说明原因。这是正常初始化的必要条件，不是全量自动探测。

## 执行边界

启动只汇总声明。打开 Config 只读本次启动的需求和最近结果。修改声明或配置后重启；检查本机资源不重新编译配置。正常和仅配置模式都仅向本机开放检测和探测输出。用户点「检查依赖」后，如有第三方探测，先集中确认本次程序与参数。确认不持久化，不能由客户端指定任意程序。

没有 `probe` 时仅查找入口；空数组表示无参数执行。每项执行一条命令，不解释 Shell 拼接。每次最多同时执行四项，每项最多五秒，两个输出流合计最多 64 KiB。超限、超时显式失败并保留已收到的部分。成功要求退出码为零；有 `expect_pattern` 时，去除首尾空白后的任一输出流还须匹配正则。无论是否声明正则、是否通过，都分别展示实际标准输出和标准错误，不提取或比较版本。

同一服务只接受一次在途全量检测，页面共享进度与完成时间。Suite 状态综合配置、宿主、环境和资源入口检查，已知检查项通过不代表已实际加载或调用。检测不授予或限制业务操作权限，不安装、修复或接触凭据。
