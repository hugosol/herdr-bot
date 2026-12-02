# 03: Task 配置与 durable Chat 发起

**What to build:** 用户保存 pi-durable Task，通过 pi-durable-test 预设及本次发起选项启动对应 Chat，进入新增且选中的 durable tab。

**Delivers:** P1, P2, P3, P4, P5, P6, P7, P8, P10, P45, P49

**Blocked by:** 02: 受管裸连 Chat 最小闭环

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 顶层 pi-durable 位于 chat 之前；普通打开/刷新保持旧默认入口及既有 HTML 阅读位置语义，旧 chat 不重复列 durable Chat。
- [ ] agent 可保存并公开读回，预设可发现且真实宿主可启动；Task 默认值与本次覆盖的 zone、命名、初始指示、模型、思考级别到达执行边界并保存为实际发起选项。
- [ ] 命名使用预先确定的例子；输入按独立固定文本核对，不能从实现重新生成预期。P4 的实际工具 cwd 证据依赖 06，由 10 唯一负责高层用例。
- [ ] 不支持的 Suite、扩展、Skill 在页面禁用，直接请求也拒绝，已有不兼容选择不得静默清空后接受；不把 Pi Suite 自动视作 durable 兼容。
- [ ] 每次独立发起产生独立 Chat 和选中的新 tab；初始化尚未确认不能伪称成功。
- [ ] 现有 chief、workflow、scheduler、Trigger 等非支持入口明确拒绝 durable 执行；从相关公开入口核对不调用 herdr、不启动越权工作，不能只保护普通发起表单。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P1 | 10 | 无 |
| P2 | 10 | 无 |
| P3 | 10 | 14 |
| P4 | 10 | 无 |
| P5 | 10 | 无 |
| P6 | 10 | 无 |
| P7 | 10 | 14 |
| P8 | 10 | 无 |
| P10 | 10 | 无 |
| P45 | 10 | 无 |
| P49 | 10 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `launch` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable launch`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:launch` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:launch"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
