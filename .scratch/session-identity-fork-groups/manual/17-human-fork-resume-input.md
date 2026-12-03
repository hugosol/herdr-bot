# 17: 人工确认 fork 与 Resume 后继续对话

**What to build:** 用户在真实 OMP 和 Pi 中分别 fork、Resume 后继续对话，确认使用当前 session 有效资格和必要上下文且没有重放初始任务。

**Delivers:** P33

**Test owner for:** P33（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 11：双宿主初始化生命周期与资源配对验收, 12：配对验收原生分组接入竞争与关闭, 13：双宿主完整就绪输入拒绝与自动压缩验收, 14：配对验收页面目标迁移与 durable 隔离, 15：受管发起角色与不明确写入配对验收

**Repositories:** bot, toolkit, tester

**Status:** ready-for-human

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 仅在全部实施及自动检查完成后开始；使用 13 准备的身份/资格预期、无任务重放步骤、脱敏证据及模板。
- [ ] OMP fork、OMP Resume、Pi fork、Pi Resume 四格分别记录用户选定模型/宿主、当前真实 session、有效资格预期、上下文和实际继续对话结果。
- [ ] 不要求模型自主交接或回答质量，不以模型自报代替身份/资格；用户确认实际继续对话，无初始任务或 Skill 重放。
- [ ] 用户自己操作真实模型账号；agent 不读凭据、不发真实模型请求、不自动签收；缺格/失败保持未验证，全部格确认前 P33 未完成。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P33 | 公开 input：fork/Resume 重新确认当前资格/上下文，不沿旧就绪 | 07 | 07 |
| P33 | OMP/Pi fork/Resume 当前上下文与新资格请求、无初始任务重放 | 13 | 13 |
| P33 | 人工真实模型：OMP/Pi × fork/Resume 四格用户确认 | 17 | 17 |

## Verification and evidence

人工按 13 的逐格步骤核对并显式确认。本票仅记录批准的真实模型例外，不转移任何实现、自动化联调或证据准备职责。

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。
