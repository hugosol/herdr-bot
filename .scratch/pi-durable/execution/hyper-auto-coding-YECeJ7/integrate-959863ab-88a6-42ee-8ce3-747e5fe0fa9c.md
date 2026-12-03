# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-07-abort-releasemd-cbaa1086-27eb-456a-",
  "heads": {
    "bot": "8715d6f5bb0d6b51dc55ee1b279a5b7066604a5e"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票 07 已在原开发分支完成同步，合并提交 `8715d6f`。保留了中止／释放与工具摘要两侧的实现和测试；工作区干净，未操作 `dev` 工作区。

- **通过**：`cargo test --manifest-path backend/Cargo.toml --test pi_durable abort_release` 3 项，完整 `pi_durable` 28 项；`npm --prefix frontend test` 400 项，前端及后端构建均退出 0。
- **后端全量**：首次 `node scripts/test-backend.mjs` 因 OAuth 刷新测试等待出站请求超时而退出 1，36 个测试目标未执行。该用例单独通过；随后以 `--binary-jobs 2 --test-threads 4` 重跑，79 个目标及 doctest 全部通过。
- **真实 Chromium**：中止后原 Node 继续回答；释放后选中相邻 Chat，全部释放后历史入口仍可访问。预持句柄确认两个 Node 退出，SQLite 读回复核了已提交记录。使用 Node `24.18.0`、durable `1.7.0`、Chromium `156.0.8078.4`，独占资源已清理。
- **浏览器全量未通过**：`npm --prefix frontend run test:browser -- --workers=4` 退出 1，330 通过、84 失败、1 跳过。其中 durable 并行用例的 Beta POST 在 5 秒内未收到回执，单独以 1 worker 运行通过。其余失败包括旧 Herdr 注册返回 `400 invalid-native-session`、历史名称多出 `Rerun` 等；未将这些修复纳入票 07。

[原始日志与退出码](C:/Users/hugos/AppData/Local/Temp/pi-durable-07-integrate-fjsQNp) · [真实页面证据](C:/Users/hugos/AppData/Local/Temp/pi-durable-07-page-aOsCjm)
