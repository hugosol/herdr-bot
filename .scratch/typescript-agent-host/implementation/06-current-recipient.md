# 06: 按当前接入唯一选定投递对象

**What to build:** 让现有消息操作对准具体原生会话或 Chat 下唯一合格的接入，不再依赖终端位置。

**Delivers:** P25

**Blocked by:** 04, 05

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 按 agent 类型与原生身份明确指定时只投给该会话；同组两个普通接入拒绝不明确的 Chat 目标，唯一普通接入可接收。
- [ ] 存在业务接入时只选它；离线、无端口或不可投递都不得改送普通接入。业务专用操作不允许降级为普通消息。
- [ ] 仅接受同机合法登记的可选动态端口，禁止自选地址。发送前核对当前接入与目标；与 04 配套确保旧端口无正文和有效凭据。当前登记以外不保存接收地址。
- [ ] 每次允许的输入一次直接 HTTP，请求与响应均有界，不探测、不轮询、不回退到终端。通过受控接收方核对实际收件者和调用次数，保持 durable 专用投递。
- [ ] 主界面分开显示可投递性、在线状态和轮次，保留空闲、工作中、等待用户输入、离线区别，不新增网页发送入口。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test session_events --test session_expiry --test session_write_boundary --test session_events_stream --test trigger`。前端用 `npm --prefix frontend test -- -t AH06` 和 `npm --prefix frontend run test:browser:build -- --grep AH06 --workers=1`。本票给相应用例加 AH06 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
