# 09: 键盘、窄屏与验收证据

**What to build:** conversation 边和 node 端点可用键盘聚焦并操作：Tab 到达、Enter/Space 选中 conversation 或展开端点、焦点可见；不依赖鼠标。390px 宽度下页面没有横向滚动，会话树仍可导航。最后运行 spec 指定的四层自动检查（前端交互、后端 scripted CLI 协议、纯投影 contract、真实浏览器验收），并准备 H1 证据：1440、768、390 三个宽度的截图，包含根 Map、子 Map、external node 和一个运行中的 Map 边；node 端点详情展开、运行概要展开的截图；运行边与 waiting 边的短录屏或 Playwright trace（不能录屏时提供 computed animation 状态和截图）；reduced motion 的截图或 computed style 证据；四层自动检查结果。

**Delivers:** P18, P19

**Blocked by:** 01, 02, 03, 04, 05, 06, 07, 08

**Repositories:** herdr-bot

**Status:** ready-for-agent

- [ ] conversation 边和 node 端点可用 Tab 聚焦，Enter/Space 执行对应操作，焦点状态可见。
- [ ] 390px 宽度下没有横向滚动；树仍可展开、选中和查看端点详情。
- [ ] 1440、768、390 截图覆盖根 Map、子 Map、external node 和运行中的 Map 边。
- [ ] 端点详情展开和运行概要展开的截图齐全。
- [ ] 运行边与 waiting 边的动画证据齐全；reduced motion 的静态证据齐全。
- [ ] 四层自动检查全部通过，并保留原始结果；不以人工验收代替自动检查。
- [ ] 不引入 SVG 横向 trunk、二维布局或视觉打磨；不改变旧运行概要的内容和交互。
- [ ] H1 人工验收项与证据一并交接给 manual 票，未确认前保持待验收。
