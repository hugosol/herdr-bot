# 05: 并行 Chat 正文、草稿与后台反馈

**What to build:** 用户在多个持续运行的 Chat 间切换，看到各自流式正文、草稿及后台完成或失败提示，操作始终作用于原目标。

**Delivers:** P11, P12, P13, P14, P18（并行交互）

**Blocked by:** 03: Task 配置与 durable Chat 发起

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 实际页面显示用户消息和受控分段助手响应，后续输入形成多轮交互；后台 tab 持续产生进度。
- [ ] 不同 Chat 使用不同固定草稿，切换后分别发送并由 provider 捕获证明接收方正确；不要求草稿跨刷新保存。
- [ ] 受控成功和失败分别落到对应后台 tab，不能以当前选中项作为异步事件归属。
- [ ] 发送或其他已支持操作后立即切 tab，不改变操作目标；运行实例身份贯穿事件归属，旧实例复活场景由 08 和 12 补齐。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P11 | 11 | 无 |
| P12 | 11 | 无 |
| P13 | 11 | 无 |
| P14 | 11 | 14 |
| P18 | 12 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `interaction` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable interaction`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:interaction` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:interaction"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
