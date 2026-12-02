# 07: 中止、继续输入与进程树释放

**What to build:** 用户中止当前 Chat 后继续输入，或强制释放目标 Chat 及工具后代；只有确认释放成功才移除 tab 和解除占用。

**Delivers:** P16, P17, P19, P20, P21, P50

**Blocked by:** 05: 并行 Chat 正文、草稿与后台反馈

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 调用原生 root.abort()，在确定等待点取消当前工作并撤回排队输入；完成前保持 aborting，不提前反馈成功。
- [ ] 确认中止后实际 Node 实例保持，可接受新输入并获得回答。
- [ ] 预先持有 Node 和实际工具后代句柄，释放确认目标全部退出，另一个 Chat 继续交互。
- [ ] 成功后移除目标 tab，选择相邻 tab；全部释放显示空工作区且历史入口仍可访问，不删除已持久化记录。
- [ ] 退出未确认时保留 tab、错误和占用，不允许第二写入者；与 08 联合完成并发 Resume 拒绝，测试 owner 为 12。
- [ ] 中止失败或未完成仍可发起强制释放，最终以真实进程树退出证明；所有操作绑定原 Chat 和运行实例。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P16 | 12 | 无 |
| P17 | 12 | 无 |
| P18 | 12 | 无 |
| P19 | 12 | 无 |
| P20 | 12 | 无 |
| P21 | 12 | 无 |
| P50 | 12 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `abort_release` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable abort_release`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:abort_release` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:abort_release"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
