# 09: 刷新重连与同次提交去重

**What to build:** 浏览器刷新或重连后重新关联活动 Chat 和持久正文；同次提交即使回执丢失，查询或重传也不重复输入。

**Delivers:** P15, P42

**Blocked by:** 08: 持久历史、显式 Resume 与单写者

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 实际页面刷新、事件流断开重连、关闭页面再打开分别验证同一活动进程身份、已有正文及输入计数，不重建进程或重发初始输入。
- [ ] 实时事件不是完整历史；重连从持久记录和当前视图补齐消息、工具终态，P28 的重建用例由 11 负责。
- [ ] 稳定请求身份结合 durable requestId，固定同一 requestId 的重复请求和丢失回执后重传不追加用户输入；独立核对 durable 输入与模型请求。
- [ ] 结果未知明确显示未知，先查询或按同一身份重传，不能自动生成新身份重发；不同独立输入不被错误合并。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P15 | 11 | 无 |
| P28 | 11 | 无 |
| P42 | 11 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `reconnect` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable reconnect`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:reconnect` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:reconnect"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
