import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import App from './app/App'
import { createSseSessionFeed } from './sessions/sseSessionFeed'
import { createZoneWatchFeed } from './zones/zoneWatch'
import './app/styles.css'
import './sessions/sessions.css'
import './tasks/tasks.css'
import './app/nier.css'
import './app/workbench.css'
import './chats/chat-creation.css'

const root = document.getElementById('root')
if (!root) {
  throw new Error('缺少 #root 挂载点')
}

// 页面唯一的数据源：与同源（开发时经 Vite 代理）的 `/api/sessions/events` 建立只读 SSE 长连接。
// 归一化在 `createSseSessionFeed` 里，组件只管消费注入的契约。
const sessionFeed = createSseSessionFeed()
// zone 入口的自动更新也走同源只读长连接；监听只观察本地状态，不触发远端 fetch。
const zoneWatchFeed = createZoneWatchFeed()

createRoot(root).render(
  <StrictMode>
    <App sessionFeed={sessionFeed} zoneWatchFeed={zoneWatchFeed} />
  </StrictMode>,
)
