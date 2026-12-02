# 02: 受管裸连 Chat 最小闭环

**What to build:** 通过现有公开 HTTP/事件 interface 发起并观察一个受管裸连 Chat，实际 Node 内直接运行固定版本 pi-durable Harness，与受控 provider 交互并写入真实 SQLite。

**Delivers:** P9, P33（Node、数据根）, P38, P39

**Blocked by:** 01: Windows 受管执行基础

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 薄 CLI 随 bot 交付，固定 durable 依赖与运行版本；每活动 Chat 一个按需 Node，不新增 worker、常驻服务或终端文本解析。
- [ ] 复用 core.chat.pi-durable.node 和 data_directory 的既有 TOML 覆盖、引用及路径解析规则，独立观察实际可执行程序和存储位置。
- [ ] 持久 Chat 身份、每次运行实例身份及 conversation 身份分离；元数据与原生对话存储职责明确，结构化回执关联 Chat 与运行实例。
- [ ] herdr-app 与 connect-bot 缺席仍可实际交互；完整初始化确认前不报告成功。承载此最小闭环必需的输入与观察，不提前宣称完整 tabs 或 Resume 已交付。
- [ ] 产品启动必须使用 01 的执行前绑定；真实后端退出/强杀及绑定失败最终由 12 验收。缺可执行程序、存储初始化失败、进程异常必须保留失败事实，为 04 的用户反馈提供真实结果。
- [ ] 限定 ADR 0021 和词汇表中 herdr 托管接入规则的适用路径，记录裸连资格和占用含义；不削弱旧 herdr 接入要求，不假装 durable 已 connect-bot 接入。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P9 | 10 | 14 |
| P33 | 10 | 14 |
| P38 | 12 | 无 |
| P39 | 12 | 无 |
| P43 | 10 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `runtime` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable runtime`，记录非零用例数、原始输出和退出码。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
