# 08: 持久历史、显式 Resume 与单写者

**What to build:** 用户释放或重启后仍可读取已保存的 Chat，显式 Resume 延续原对话和实际发起选项，同时拒绝并发写入与不能安全恢复的状态。

**Delivers:** P22, P23, P24, P25, P26, P27, P46, P47, P48；P18（旧实例事件）

**Blocked by:** 07: 中止、继续输入与进程树释放

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 真实 SQLite 已提交记录在释放、强杀及后端重启后可读；预先保存预期记录，不承诺未持久化片段零丢失。
- [ ] 修改来源 Task 后 Resume 仍保持 Chat 身份、正文与原实际选项，用新运行实例打开原 conversation；不重发初始指示，不静默新建 Chat。
- [ ] 已打开 Chat 的 Resume 仅聚焦 tab；并发独立调用者、启动/释放交错和第二后端指向相同存储时至多一个写入 Harness，启动未确认及释放未确认仍保留互斥。
- [ ] 存在待恢复工作时，后端启动及只读历史访问不调用工具/provider；只有显式 Resume 才继续未完成 durable 工作。
- [ ] 已 abort 确认的工作经释放、重启和 Resume 后不重跑；以请求及工具效果独立核对。
- [ ] 原 cwd 移除时拒绝恢复，无替代目录执行且历史保留；存储缺失、损坏、不完整初始化分别拒绝，无替换记录和静默新发起。
- [ ] 旧运行实例迟到的事件和回执不能覆盖新实例；历史工具原生状态不表示仍在执行，已释放 Chat 明确显示释放事实。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P18 | 12 | 无 |
| P21 | 12 | 无 |
| P22 | 12 | 无 |
| P23 | 12 | 15 |
| P24 | 12 | 15 |
| P25 | 12 | 无 |
| P26 | 12 | 无 |
| P27 | 12 | 无 |
| P28 | 11 | 无 |
| P46 | 12 | 无 |
| P47 | 12 | 无 |
| P48 | 12 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `history_resume` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable history_resume`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:history_resume` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:history_resume"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
