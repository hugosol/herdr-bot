# 38: 将后端残留的 Herdr App 和 TUI 选择规则迁到 TypeScript

**What to build:** 将识别具体宿主的规则交给相应的 TypeScript 实现。保留原生启动、恢复、状态扩展、路径解析及旧部署升级行为。此票记录后续工作，不属于统一 `agent-host/*/index.mts` 接口的本轮改动。

**Status:** needs-triage

**Repositories:** bot

**Seams:** S5、S6。关联 [37：旧部署迁移](37-herdr-cutover.md) 和 [行为契约](../contract.md)。

## 运行时规则

- **TUI 状态扩展。** [HerdrClient::configured](../../../backend/src/herdr/client.rs#L19) 按入口路径末尾的 `agent-host/herdr-tui/index.mts` 设置 `tui_status`。[select_host](../../../backend/src/herdr/native_status/mod.rs#L7) 在其他宿主上过滤 [两个扩展 ID](../../../backend/src/herdr/native_status/tui.rs#L5) `omp-herdr-agent-state`、`pi-herdr-agent-state`。让 TUI 声明需要的状态扩展，避免后端根据文件名推断。覆盖[发起](../../../backend/src/chats/mod.rs#L380)、[恢复](../../../backend/src/chats/resume.rs#L459)、[chief 委派](../../../backend/src/chief_delegation.rs#L498)及 [pi-durable 发起外部 Task](../../../backend/src/pi_durable/external_task.rs#L82)。不能按字符串删除用户的原生参数。
- **私有程序路径。** [配置加载](../../../backend/src/config.rs#L903) 只为 `agent-host/herdr-app/index.mts`、`agent-host/herdr-tui/index.mts` 特判 `executable`、`app_executable`、`core_executable`。由实现声明哪些字段是命令路径。保留裸 PATH 名称、根变量及相对于声明配置文件的路径语义，拒绝空值。不要把任意第三方字符串当作路径。

## 部署规则，需另行确定迁移时机

- **App 固定操作。** [Operations::selected](../../../backend/src/config.rs#L767) 按注册名 `active == "app"` 而非入口路径选择 `[operations.app]` 的启动和停止脚本。未提供专用绑定时使用顶层绑定。核对[启动入口](../../../backend/src/main.rs#L42)与[服务装配](../../../backend/src/lib.rs#L306)。迁移选择规则不等于把服务端固定脚本交给 AgentHost 执行。
- **旧 `[core.herdr]` 转换。** [prepare](../../../backend/src/config/migration.rs#L27) 写入三个入口与私有配置，[旧默认值](../../../backend/src/config/migration.rs#L122) 包括 TUI、`herdr`、`herdr-app`、`hc`。迁移发生在后端选定宿主之前，不能依赖已启动的 Worker。区分可移出的宿主字段映射与须保留的文件协调、备份及失败恢复，遵守 [ADR 0016](../../../docs/adr/0016-unified-file-persistence.md)。

## 验收条件

- [ ] 先固定注册名与文件名不一致时的预期，再覆盖官方入口改名、同一入口注册别名、第三方注册名恰好为 `app` 的情形。未选中的实现不执行。
- [ ] Pi、OMP 在 TUI 仍加载对应状态扩展，App 与 Direct 不误载。主配置和本机配置分处不同目录时仍解析到原有程序。
- [ ] App 专用绑定与默认绑定的选择保持一致。旧配置显式 App、显式 TUI、省略 backend、已有新配置及重复启动均保留原有选择。仅使用隔离配置，不修改用户部署。
- [ ] 不把公共进程归属核验、接入资格、connect-bot 协议或固定脚本执行权限移交给宿主。普通第三方无需为上述官方行为新增必填接口。
