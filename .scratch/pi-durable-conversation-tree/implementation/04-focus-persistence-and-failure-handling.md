# 04: focus 恢复、幂等与失败处理

**What to build:** 运行实例存活期间，页面刷新或 SSE 重连后恢复当前 focused conversation；后端重启或 Resume 从根 conversation 开始，不持久化 focus。树实时更新时保留选中边；重复 focus 同一 conversation 是幂等的；旧 focused conversation 的迟到 frame 不进入新正文。focus 失败时保留上一个 conversation 的正文和选中状态，并显示错误；focus pending 时 composer 禁用，确认后才允许输入。

**Delivers:** P6, P23

**Test owner for:** P22 的选中保留、幂等和迟到 frame 覆盖项

**Blocked by:** 02, 03

**Repositories:** herdr-bot

**Status:** ready-for-agent

**Coverage partition — P22**

| Coverage item | Ticket | Test owner |
|---|---|---|
| 树更新保留选中边 | 04 | 04 |
| 重复 focus 同一 conversation 幂等 | 04 | 04 |
| 旧 focused conversation 的迟到 frame 不进入新正文 | 04 | 04 |
| 展开的 node 端点随 snapshot 更新保留展开状态 | 06 | 06 |

- [ ] 页面刷新或 SSE 重连后恢复当前 focused conversation 的选中状态和正文；运行实例仍在时才恢复。
- [ ] 后端重启或 Resume 后从根 conversation 开始，不恢复旧 focus。
- [ ] 树更新时保留选中边，不因实时分支更新跳回根。
- [ ] 重复 focus 同一 conversation 不重复建立 watch、不重复创建进程、不重置正文。
- [ ] 旧 focused conversation 的迟到 frame 不进入新 conversation 的正文。
- [ ] focus 失败时保留上一个 conversation 的正文和选中状态，并显示用户可见错误。
- [ ] focus pending 时 composer 禁用；确认成功后才允许输入。
- [ ] 页面 mock 覆盖 focus error adapter、迟到 frame 和幂等；durableInteraction 浏览器重连续测试覆盖 focus 恢复。
- [ ] 不新增持久 focus 状态；恢复只覆盖运行实例存活期间。
