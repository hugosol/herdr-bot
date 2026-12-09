# 09 键盘、窄屏与 H1 证据

Ticket: [09-keyboard-responsive-and-acceptance-evidence.md](../implementation/09-keyboard-responsive-and-acceptance-evidence.md)
Contract: P18、P19，以及 H1 视觉与响应式证据。

## 证据清单

| 文件 | 覆盖 |
| --- | --- |
| `h1-1440-root-child-external-running.png` | 1440px：根 Map、子 Map、external node、运行中的子 Map 边，以及等待中的 Map 边 |
| `h1-768-root-child-external-running.png` | 768px：同一结构 |
| `h1-390-root-child-external-running.png` | 390px：同一结构，页面无横向滚动 |
| `h1-390-focus-visible.png` | 390px：键盘 Tab 后的 conversation 边焦点环 |
| `h1-1440-node-endpoint-details.png` | node 端点详情内联展开，正文仍可见 |
| `h1-1440-run-summary.png` | 旧“运行概要”展开，内容与交互未改 |
| `h1-1440-running-and-waiting-edges.png` | 会话树裁图：运行边与 waiting 边 |
| `h1-reduced-motion.png` | `prefers-reduced-motion: reduce` 下的静态边 |
| `h1-animation-states.json` | 运行边/等待边/reduced motion 的 computed animation 状态与 390px 溢出测量 |
| `h1-trace.zip` | 同一浏览器流程的 Playwright trace（截图、快照、源） |
| `checks-frontend-durableInteraction.txt` | 前端交互层原始结果 |
| `checks-backend-native-scheduler.txt` | 后端 scripted CLI 协议层原始结果 |
| `checks-projection.txt` | 纯投影 contract 层原始结果 |
| `checks-browser-pi-durable-focused.txt` | 本功能真实浏览器定向验收原始结果 |
| `checks-browser.txt` | 完整浏览器验收原始结果（含仓库既有失败，见下） |
| `checks-browser-attempt1-wrong-module.txt` | 第一次完整浏览器尝试；`NATIVE_WORKFLOW_MODULE` 指向错误模块，保留作失败留档，不用于结论 |

## 复现

前置：Bun 1.4.4 安装 `frontend` 依赖；`npm --prefix pi-durable ci --engine-strict`；本机 Chrome。
浏览器原生用例另需 candidate bundle。本次使用的构建命令：

```sh
cd <pi-pidgin-worktree>
bun build ./entrypoints/pi-durable/durable-workflow.ts --target=node --format=esm \
  --outfile <absolute-path>/native-workflow.mjs
```

前端交互层：

```sh
npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx
```

后端协议层：

```sh
cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler
```

纯投影层：

```sh
node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs
```

浏览器层（完整入口；`NATIVE_WORKFLOW_MODULE` 必须为绝对路径）：

```sh
NATIVE_WORKFLOW_MODULE=<absolute-path>/native-workflow.mjs \
  npm --prefix frontend run test:browser:build
```

重新生成本目录的截图与 trace：

```sh
cd frontend
HERDR_DURABLE_EVIDENCE_DIR=<this-directory> \
NATIVE_WORKFLOW_MODULE=<absolute-path>/native-workflow.mjs \
  npx playwright test browser-tests/chats/creation/durableKeyboardResponsive.spec.ts --workers=1
```

未设置 `HERDR_DURABLE_EVIDENCE_DIR` 时，截图与 trace 写入 Playwright 默认的 test-results 目录。

## 自动检查结果

| 层 | 命令 | 结果 |
| --- | --- | --- |
| 前端交互 | `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx` | 45 passed（新增键盘用例通过） |
| 后端 scripted CLI 协议 | `cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler` | 13 passed, 42 filtered out |
| 纯投影 contract | `node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs` | 9 passed |
| 真实浏览器（本功能定向） | `npx playwright test durableInteraction.spec.ts durablePhaseAnimation.spec.ts durableKeyboardResponsive.spec.ts nativeScheduler.spec.ts --workers=1` | 8 passed |
| 真实浏览器（spec 指定的完整入口） | `npm --prefix frontend run test:browser:build` | 340 passed, 22 failed, 1 skipped |

完整浏览器入口的失败不是本票改动引入的；所有失败文件均不在本票 diff 中，产品代码与 `dev` 相同。抽查 `navigation`、`schedulerBotProblems`、`suites` 在 `--workers=1` 下单独运行仍失败。native External/Handoff/Scripts/Workflow 用例还依赖候选 native workflow bundle；仓库未锁定该候选产物，本次使用 pi-pidgin `dev` 构建的 bundle。完整原始结果保留在 `checks-browser.txt`。因此“四层自动检查全部通过”尚未成立，需由集成或对应票据处理这些既有失败并锁定候选 bundle 后再复跑完整入口。

## P18 / P19 自动断言

- P18：`durableKeyboardResponsive.spec.ts` 在 390×844 下断言 `document.documentElement.scrollWidth`、`document.body.scrollWidth` 和会话树 `scrollWidth` 均不超过可视宽度；展开端点详情后重复断言；用键盘选中 conversation、展开/收起两个 node 端点，并以 `toBeInViewport` 断言控件与详情在视口内。
- P19：新增 App 级 mock 用例从根边 Tab 到子 Map 边，Enter 切换 conversation，Tab 到 node 端点，Space 展开/收起详情，Shift+Tab 回根边并用 Space 切回根 conversation；浏览器用例断言键盘焦点的 computed `outline` 为 2px 实线，并保留焦点截图。

## H1 人工验收状态

H1 的视觉与响应式判断仍待用户确认。上面的截图、trace、computed animation 状态与四层自动结果已准备；横向 trunk、SVG 几何和视觉打磨不在本票范围。截图使用真实 Chrome + 受控 HTTP/SSE fixture；真实后端覆盖由 `nativeScheduler.spec.ts` 的浏览器用例提供。
