import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import App from './app/App'
import { bindViewport } from './app/viewport'
import { ConfigPanel } from './config/ConfigPanel'
import { loadConfigMode } from './controllers/configController'
import { createSseSessionFeed } from './sessions/sseSessionFeed'
import { createDockWatchFeed } from './docks/dockWatch'
import './app/styles.css'
import './sessions/sessions.css'
import './tasks/tasks.css'
import './app/nier.css'
import './app/workbench.css'
import './agents/agent-launch.css'

const root = document.getElementById('root')
if (!root) {
  throw new Error('缺少 #root 挂载点')
}

function migrateConsoleStorage() {
  try {
    for (const key of Object.keys(localStorage)) {
      if (!/^orchestrate(?:\.(?:desktop-panel|drawer-height)$|:(?:pending|approval-intents):)/.test(key)) continue
      const target = 'console' + key.slice('orchestrate'.length)
      const value = localStorage.getItem(key)
      if (value === null || localStorage.getItem(target) !== null) continue
      localStorage.setItem(target, value)
      localStorage.removeItem(key)
    }
  } catch { /* Storage may be blocked or full. Keep unmoved entries for the next load. */ }
}

migrateConsoleStorage()
bindViewport()
const page = createRoot(root)
page.render(<main className="panel"><p role="status">正在读取启动模式……</p></main>)
void loadConfigMode().then(mode => {
  page.render(<StrictMode>
    {mode === 'normal'
      ? <App sessionFeed={createSseSessionFeed()} dockWatchFeed={createDockWatchFeed()} />
      : <main className="panel panel--wide layout-content"><ConfigPanel configOnly /></main>}
  </StrictMode>)
}, () => {
  page.render(<main className="panel">
    <p className="inspector-note" role="alert">无法确认启动模式。请检查服务连接后刷新页面。</p>
  </main>)
})
