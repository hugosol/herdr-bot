# 22: 公共 Node 启动并复用唯一选中的宿主实现

**What to build:** 部署者按名称选择一个本机可信实现。后端启动即验证并加载，连续调用复用 Worker，不要求开启 pi-durable。

**Delivers:** P48, P49, P54

**Blocked by:** 15

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] P48：未选入口分别为缺失依赖和可观察的加载标记，二者均不执行；修改 active 和私有配置后只有重启才切换真实启动者。
- [ ] P49：缺选中项、入口加载失败、导出无效、无 launch、私有配置错误、Node 不兼容逐项拒绝启动，有具体脱敏错误和非零退出，不能改用 Direct。
- [ ] P54：仅配置公共 Node 与一个可执行的最小实现，不准备 durable 认证或数据；核对首次加载与多次实际启动复用同一 Worker。另验启用 durable 时要求精确 Node 版本。
- [ ] 区分未配置和无效配置，保留旧 Herdr 部署可用至 37。Worker 是执行环境，不是安全沙箱。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test herdr_config --test path_config --test runtime_data --test pi_durable`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
