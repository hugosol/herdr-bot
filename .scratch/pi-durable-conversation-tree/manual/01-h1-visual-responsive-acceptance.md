# 01: H1 视觉与响应式人工验收

**What to build:** 对已完成的最简嵌套列表版会话树做人工视觉与响应式验收。查看并确认：1440、768、390 三个宽度下根 Map、子 Map、external node 和运行中 Map 边的显示；node 端点详情展开和运行概要展开；运行边与 waiting 边的动画差异；reduced motion 的静态表现；四层自动检查结果。只验收已实现的最简版本；横向 trunk、SVG 几何、间距和动画风格细化不在本票范围。

**Delivers:** enabling: H1 人工验收（验证 P3、P7、P8、P12、P13、P14、P18；不新增 contract promise）

**Blocked by:** implementation 09

**Repositories:** herdr-bot

**Status:** ready-for-human

- [ ] 三个宽度的截图已审阅，树和正文可读、可导航，390px 无横向滚动。
- [ ] node 端点详情内联展开且不覆盖正文；运行概要默认折叠、展开后内容完整。
- [ ] 运行中的 Map 边有动画，waiting 边保持静态；reduced motion 下没有动画。
- [ ] 四层自动检查结果已查看；未把自动结果当作人工视觉确认。
- [ ] 确认视觉与响应式通过，或记录具体问题并退回 09；未确认前不得声称 H1 完成。
