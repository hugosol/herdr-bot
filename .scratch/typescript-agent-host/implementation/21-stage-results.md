# 21: 分别展示启动、接入和初始输入的结果

**What to build:** 让用户从发起、恢复和自动化结果看清已发生的事实以及下一步能做什么。

**Delivers:** P38

**Test owner for:** P38（全部客观结果与截图；40 只评体验）

**Blocked by:** 07, 17, 20

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S1、S2

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 按适用入口分别覆盖未启动、启动未知、接入超时、无需输入、未提交、明确拒绝、结果未知、已发起原生调用。后续失败不能抹去较早事实，不能声称业务已完成。
- [ ] 接入失败不虚构卡片；已接入时保留历史和继续操作。缺少可选能力与已有能力意外丢失分开，拒绝与可能已发送清楚区分，不诱导自动重发。
- [ ] 为 40 准备每格打包页面截图、对应公开后端结果和可继续操作记录，注明不可用原因。33 负责真实进程故障对照，本票不代用户评价提示质量。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test chat_resume_timeout --test trigger`。前端用 `npm --prefix frontend test -- -t AH21` 和 `npm --prefix frontend run test:browser:build -- --grep AH21 --workers=1`。本票给相应用例加 AH21 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
