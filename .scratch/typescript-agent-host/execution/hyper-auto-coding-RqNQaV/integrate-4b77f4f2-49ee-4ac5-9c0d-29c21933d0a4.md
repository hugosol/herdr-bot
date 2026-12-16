# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-37-herdr-cutovermd-c0548d3c-57cd-40bc-",
  "heads": {
    "bot": "7f633799002a5b26ea3470a4ea31bd7723c41f5a"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

37-herdr-cutover 集成验收通过，修复已提交原开发分支：`7f633799002a5b26ea3470a4ea31bd7723c41f5a`。同步无冲突，提交后无剩余变更。

修复了 Worker 串行阻塞独立启动、TUI 慢启动取证、旧配置夹具和过时断言，以及测试结束时 Worker 未退出的问题。

| 验收命令 | 最终结果 |
|---|---|
| `node scripts/test-backend.mjs` | 76 个目标全部通过，769 项通过，7 项默认忽略；doctest 通过 |
| 票据指定 8 个 Cargo 测试目标 | 152 项通过 |
| `npm --prefix frontend test` | 461 项通过 |
| `npm --prefix frontend run test:browser:build -- --workers=6` | 413 项通过，1 项人工符号链接测试跳过 |
| `npm --prefix frontend run test:browser:partition` | 通过 |
| Node、Bun、Schema、文档检查 | 112、2、1 项及文档链接检查通过 |
| `cargo test --test pi_durable real_durable_dispatch -- --ignored` | 独立执行通过 |

按授权只读归档 pi-pidgin `cb933b747014c3187e4d5072a3f9b0be018fc7cd`，使用 Bun 1.4.4 锁定安装并构建 native-workflow，产物 SHA-256 为 `1b086c0bc62a3057abecd870d9181a2816c9c01f40fcffa3659245099e5c7c98`。

最终生产后端重建成功，13 次隔离启动验收全部通过，覆盖三类迁移、重启、改选、Direct 默认、无效配置及备份冲突；实际模块加载和所属进程退出均已核验。

证据与首次失败日志：`%TEMP%\i37-DhbuDB`。未执行需额外授权的真实网卡、mDNS 和符号链接专项。未操作集成工作区，可由宿主排队合入。
