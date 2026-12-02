# 14: H1 指定本机认证与真实模型多轮验收

**What to build:** 由用户使用明确授权的本机 Pi auth 和所选真实模型，发起 durable Chat 并完成多轮对话，确认实际认证与 provider 兼容性。

**Delivers:** P3, P7, P9, P14, P33, P34（H1）

**Blocked by:** 10: 发起、认证与失败矩阵跨仓验收, 11: 并行对话与工具展示跨仓验收, 12: 生命周期、恢复与单写者跨仓验收, 13: 旧 herdr 路径兼容与支持说明

**Repositories:** bot, tester

**Status:** ready-for-human

**Owner type:** 人工验收

**Verification:** 未验证；仅用户明确确认后更新。

## Acceptance criteria

- [ ] 开始前 10–13 的全部自动检查通过；取得 10/11 准备的操作步骤、独立预期、非敏感配置摘要和脱敏证据位置，缺自动证据不转为人工补测。
- [ ] 用户明确指定 auth、模型及思考级别，授权相应读取/刷新和真实模型外网请求；不得自动发现常用凭据或把 contract 批准视为凭据授权。
- [ ] 通过 pi-durable-test 发起真实 Chat，记录所选 Node/durable/provider 版本、配置摘要和公开 Chat 身份；herdr-app/connect-bot 不作为依赖。
- [ ] 实际 provider 接受所选模型与认证并完成多轮交互；配置回显、auth 文件可读或受控 provider 成功均不计为通过。
- [ ] 保留脱敏对话记录和实际请求兼容证据，不保存 token；留下原 Chat 供 15 释放及恢复。
- [ ] 只有用户逐项确认 H1 后才闭合本人工覆盖；失败或未执行保持未验证，不自动换模型或重试到通过。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## Coverage partition

下表每项由本票唯一拥有；AUTO 与 H1/H2 为不同分区。多个实现贡献票不产生多个高层测试 owner。

| Promise | Coverage item | 实现贡献票 | 测试／验收 owner |
| --- | --- | --- | --- |
| P3 | H1 真实模型发起 | 03 | 14 |
| P7 | H1 实际 provider 接受所选模型及配置 | 03 | 14 |
| P9 | H1 无 herdr-app/connect-bot 的真实模型交互 | 02 | 14 |
| P14 | H1 真实多轮及脱敏记录 | 05 | 14 |
| P33 | H1 指定本机 auth 与模型实际可用 | 02, 04 | 14 |
| P34 | H1 真实认证兼容 | 04 | 14 |

## 人工执行与确认

不运行设施自测或受控 provider 来替代本票。所有自动化联调和步骤/证据准备已分配 implementation；本票不承担脚本开发或自动故障矩阵。按准备材料在同一已验收产品版本上执行，仅增加本票明确授权的真实模型操作。

记录实际执行者、版本、时间、所选模型、非敏感配置、每项预期/实际结果、脱敏证据位置及用户确认。存在失败、尚未执行或授权不足的项保持未验证，不用 mock、配置回显或其他 provider 的结果补齐。缺陷返回对应 implementation 修复并重跑受影响检查，不能缩减 contract。
