# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-14-workflow-acceptancemd-f72988eb-7db8",
  "heads": {
    "bot": "3175c9ad7385baab906df0c586d9b2cf42bee8de",
    "pidgin": "b6c98099e3af115d70ce8a06df64cea2da36604a",
    "tester": "aa6f06e2652b3561c2ceb4a5b839d2706ca03417"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

14 票专项及 12／14／15 共享全量已通过，三仓原开发分支均干净，无遗留冲突，未操作集成工作区。

| 仓库 | 最终提交 | 回归结果 |
|---|---|---|
| bot | `3175c9ad73` | 后端 76 个目标、742 项通过；脚本 75、前端 457、浏览器 383 项通过 |
| pidgin | `b6c98099e3` | `typecheck`、`check:integrations`、`bun run test` 通过，2091 项零失败 |
| tester | `aa6f06e265` | Python 333 项通过、3 项可选旧设施跳过；JS 4 项通过 |

**AH14 正式验收**：同步前及汇合后各运行一次 `accept-agent-host-workflow --cases all`，均为 16/16、退出码 0。汇合后确认 16 次输入、8 次分开发起屏障、88 条所属进程退出记录，清理错误为零。Cargo 定向 72 项、独立真实 durable 派发、AH14 安装端 dock 8 项均通过。

**修复**：tester 提交 `aa6f06e265`，将 CLI 转发参数取证与禁止终端输入的宿主夹具分离，另验证真实夹具拒绝。定向 4 项及修复后全量均通过。pidgin 首轮依赖和 Git 启动问题通过绑定校验过的官方 TLC 1.7.4、实际 JDK、Git 和 Git Bash 解决，未放宽超时或断言。

未运行需另行授权的真实网卡、符号链接及旧 manager 可选设施；不计入通过数。原始失败、离线复判、两轮正式矩阵、命令与退出码均独立保留。

证据索引：`C:/Users/hugos/AppData/Local/Temp/ah14i-HtEsBQ/shared/index.json`。
