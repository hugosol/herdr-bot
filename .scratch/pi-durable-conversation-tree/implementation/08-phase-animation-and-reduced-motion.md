# 08: phase 动画与 reduced motion

**What to build:** 为树中已加载的 conversation 从 `pi.live` 投影 `phase`：`generating`、`tools`、`waiting`、`after-run`、`idle`、`failed`。`generating` 或 `tools` 的 Map conversation 边显示流动动画；`waiting` 和 `after-run` 显示静态状态；virtual 边没有 conversation，不参与动画。`prefers-reduced-motion` 下使用静态文字或静态标记，不播放动画。只为树中已加载的 conversation 读取 phase，不为所有分支建立实时 watch，不预取整棵树。切换 focus 不 abort 之前的 conversation；未 focused 的 conversation 继续运行，phase 继续更新。

**Delivers:** P13, P14, P24

**Blocked by:** 02

**Repositories:** herdr-bot

**Status:** ready-for-agent

- [ ] 纯投影测试断言已加载 conversation 的 `phase` 出现在 frame 中，且不新增持久字段。
- [ ] `generating` 或 `tools` 的 Map conversation 边有动画；`waiting`、`after-run`、`idle`、`failed` 保持静态。
- [ ] virtual 边不显示动画，即使其关联 node 有 status。
- [ ] `prefers-reduced-motion` 下不播放动画，显示静态状态或标记；浏览器 computed style 验证。
- [ ] focus 切换只改变 focused watch，不 abort 之前的 conversation；未 focused 的 conversation phase 继续更新。
- [ ] 只为已加载的树内 conversation 读取 phase；不预取所有 conversation，不为未展开分支建立 watch。
- [ ] 页面 mock 覆盖各 phase 和 reduced motion；浏览器测试覆盖运行边与 waiting 边的 computed animation 状态。
