# 04: Pi 认证与失败可见性

**What to build:** 使用指定 Pi 认证进行模型访问，并让认证、启动、存储、模型与协议失败在公开界面明确可见，不伪造成功或更换 provider。

**Delivers:** P33（认证来源）, P34, P35, P36, P37, P43

**Blocked by:** 02: 受管裸连 Chat 最小闭环

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] auth_file 沿用既有 TOML 解析规则，通过支持文件锁和 OAuth 刷新的 CredentialStore 接入；不复制独立 token 快照，不手写竞争刷新。
- [ ] 使用独占测试凭据和受控 token 轮换验证并发刷新串行读改写、实际刷新请求和最终凭据；不触碰用户常用 auth。
- [ ] 缺失凭据、无效凭据、过期且刷新失败分别产生明确错误，出站记录证明无模拟模型或替代 provider 回退。
- [ ] 凭据哨兵覆盖成功及失败：页面响应、事件流、日志、Chat 元数据均不得包含凭据。范围限定认证集成，不增加工具沙箱或任意助手内容过滤。
- [ ] P43 分别覆盖缺可执行程序、不可写存储、无效模型、异常退出、畸形回执；保留已发生的部分效果，不以第一段 stdout 或进程存在报告启动成功。
- [ ] 记录 Node/durable/认证格式及 provider 适配版本；受控成功不认证真实账号兼容，H1 由 14 执行，材料由 10 准备。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P33 | 10 | 14 |
| P34 | 10 | 14 |
| P35 | 10 | 无 |
| P36 | 10 | 无 |
| P37 | 10 | 无 |
| P43 | 10 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `auth_errors` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable auth_errors`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:auth_errors` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:auth_errors"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
