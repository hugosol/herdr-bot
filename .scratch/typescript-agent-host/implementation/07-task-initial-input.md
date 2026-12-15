# 07: 发起 Chat 时只按本次模式提交初始指示

**What to build:** 在现有 App、TUI 上将发起 Chat 的初始输入改投当前接入。用户能分辨无需发送、明确拒绝和可能已发送。

**Delivers:** enabling: unblocks P8, P35, P36, P42

**Blocked by:** 06

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S1、S2、S3

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 同一 Task 的两种模式都保存实际选项、登记和环境；仅启动时 Chat 初始输入为空，不执行正文或 Skill。没有初始指示也不提交空消息。
- [ ] 就绪且身份核验成功后才提交。名称、参数、附加指示与普通文本保持不同语义，禁止用拼接的命令模拟 Skill。
- [ ] 删去该路径的 Herdr 输入和阻塞重试；丢回执、未观察到工作状态、刷新界面都不补发。迁移旧重试与等待文案的受影响断言。
- [ ] 明确失败与未知结果分别在发起结果和会话处提示原因、可能已发送与不会重发；历史可读，仍能原生继续。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test chat_creation_detached --test tasks`。前端用 `npm --prefix frontend test -- -t AH07` 和 `npm --prefix frontend run test:browser:build -- --grep AH07 --workers=1`。本票给相应用例加 AH07 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
