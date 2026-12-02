# 01: Windows 受管执行基础

**What to build:** 为后续裸连 Chat 提供执行前即受 Windows Job 约束的本机运行能力；本票不开放不受管的产品发起入口。

**Delivers:** enabling: unblocks P9, P19, P38, P39

**Blocked by:** None (can start immediately)

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 使用真实 Node 及其实际工具后代验证每 Chat 一个 Job、KILL_ON_JOB_CLOSE、仅后端持有且子进程不继承 Job 句柄、后代不得脱离。
- [ ] 子进程挂起创建，在恢复执行前完成绑定；受控绑定失败时确认未开始业务执行且进程已退出。
- [ ] 预先取得进程句柄，分别验证所属父进程正常退出及强杀后的后代退出；不以 PID 查询、目录删除或模拟清理器作为证明。
- [ ] 基础设施用例只证明机制；产品后端退出的 P38/P39 高层用例归 12。不得将本票标为这些承诺已经完成。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。


## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `windows_owned_runtime` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable windows_owned_runtime`，记录非零用例数、原始输出和退出码。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
