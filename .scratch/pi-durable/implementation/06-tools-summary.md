# 06: 四工具执行与单行调用摘要

**What to build:** Chat 实际使用 read、write、edit、bash，在页面以每次调用一行的原生状态摘要展示操作，而不展示工具明细。

**Delivers:** P28, P29, P30, P31, P32, P44；贡献 P4 的工具执行路径

**Blocked by:** 05: 并行 Chat 正文、草稿与后台反馈

**Repositories:** bot

**Status:** ready-for-agent

**Owner type:** 单仓开发

## Acceptance criteria

- [ ] 四工具在独占目录实际执行，用预先写定的文件字节、修改结果和命令效果验证，不让模型回答代替文件证据；zone 是 cwd 而不是沙箱。
- [ ] 以 conversation、调用所属记录和 callId 关联同次调用，进度更新原行；历史及重连重建沿用该关联，不新增重复行。
- [ ] read 展示 path 及存在时 offset/limit，write/edit 展示 path，bash 展示原 command 及存在时 timeout；不同目录同 basename 可区分。
- [ ] 固定多行和长命令例子验证压单行及省略行为，不把管道简化成程序名。
- [ ] pending/running/sleeping/waiting/done 原样显示；实际工具覆盖可达状态，确定视图夹具补足渲染并标明不能证明执行。
- [ ] done 的 isError 结果单独报错，缺结果不推断成功；固定哨兵不得出现在工具摘要的写入正文、替换明细、返回内容、stdout/stderr 中，不扩大为助手回答过滤。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## 高层 coverage 归属

| Promise | AUTO 测试 owner | 补充人工 owner |
| --- | --- | --- |
| P4 | 10 | 无 |
| P28 | 11 | 无 |
| P29 | 11 | 无 |
| P30 | 11 | 无 |
| P31 | 11 | 无 |
| P32 | 11 | 无 |
| P44 | 11 | 无 |

本票仅负责上述承诺与本票 What to build/Acceptance criteria 对应的实现贡献；其他贡献票及各用例分区见指定 owner 的 Coverage partition。

## 定向检查与完成证据

本票建立或扩展 bot 的 `pi_durable` 后端集成测试 target，按 `tools` 分组，以公开操作及实际运行效果验证本票行为；这是本轮要交付的测试入口，不表示当前已存在或已经通过。01 建立入口，后续票扩展自己的业务分组，不让一个分组等待未来票才能变绿。

- 从本票 bot worktree 根运行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable tools`，记录非零用例数、原始输出和退出码。
- 页面行为变化由本票的前端交互用例覆盖，统一以 `pi-durable:tools` 标记，从 bot 根运行 `npm --prefix frontend test -- --testNamePattern "pi-durable:tools"`；必须实际选中相应行为用例。另从真实页面观察本票支持的操作，不以组件测试替代视觉验证。
- 薄 CLI 或共享调用者被本票修改时，运行其受影响的定向测试并记录实际命令；返回值/事件含义变化同时覆盖调用者。不得仅用编译、无异常或源代码文本断言证明行为。
- 在最后一次修改后通过本票全部命名场景及错误路径；记录所用 Node/durable/构建版本、独占资源和清理结果。票内定向通过不代表后续跨仓或人工 coverage 已完成。
