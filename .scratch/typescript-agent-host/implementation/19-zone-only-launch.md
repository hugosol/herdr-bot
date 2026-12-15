# 19: 仅按 zone 发起并迁移旧展示字段

**What to build:** 用户不再选择 Herdr Workspace。各入口只用工作位置和业务选项，历史与 Trigger 发起配置快照不再保存展示位置。

**Delivers:** P2, P17

**Blocked by:** 15

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S1、S2、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 发起 Chat、Rerun、Trigger 主动作与备用动作、委派分别覆盖表单、预检、请求和发起；有效 zone 不因没有 Workspace 而被拒绝。读回实际保存快照。
- [ ] 按 ADR 0016 协调旧配置、历史和快照迁移。使用隔离旧样本，保留原生身份、分组、备忘、模式、Suite、zone、输入、动作和关联，重启后能再次发起或恢复。
- [ ] 新写入不含历史 Workspace、Space、Tab、Pane 和选择字段；不误删除部署默认放置配置。模拟写入失败和重跑，不能留下半份记录，不操作用户数据。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test history_workspace --test session_history --test trigger --test chief_delegation`。前端用 `npm --prefix frontend test -- -t AH19` 和 `npm --prefix frontend run test:browser:build -- --grep AH19 --workers=1`。本票给相应用例加 AH19 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
