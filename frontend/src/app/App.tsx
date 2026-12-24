import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type TouchEvent as ReactTouchEvent } from 'react'
import './navigation.css'
import { useIsMobile } from './viewport'
import { ENTITY_ICON_PATHS } from './EntityLinkLabel'
import { NierButton } from './NierButton'
import { NierTitleText } from './NierTitleText'

import { runOperation, type FailureKind, type OperationCall, type OperationName, type OperationResult } from '../controllers/serverController'
import { TasksPanel } from '../tasks/TasksPanel'
import { SuitesPanel } from '../suites/SuitesPanel'
import { DocksPanel } from '../docks/DocksPanel'
import { AgentPanel, selectedHistoryAgentId } from '../agents/AgentPanel'
import { ChiefEntry } from '../agents/ChiefEntry'
import { AgentLaunchDialog } from '../agents/AgentLaunchDialog'
import { ConsoleAgentWorkspace } from '../agents/ConsoleAgentWorkspace'
import { ConsoleAgentHistory } from '../agents/ConsoleAgentHistory'
import { fetchActiveConsoleAgents, type ConsoleAgent } from '../controllers/agentController'
import { SchedulerPanel } from '../scheduler/SchedulerPanel'
import { TriggerPanel } from '../triggers/TriggerPanel'
import { ConfigPanel } from '../config/ConfigPanel'
import { createConfigSession } from '../config/DetailList'
import { EMPTY_SESSION_FEED, type SessionFeed } from '../sessions/sessionFeed'
import { ShutdownControl } from '../server/shutdown/ShutdownControl'
import { useSessionFeedSnapshot } from '../sessions/useSessionFeed'
import type { DockWatchFeed } from '../docks/dockWatch'
import { selectedReaderLocation } from '../docks/reader/readerLocation'
import type { SchedulerNavigation } from '../scheduler/navigation'

type PanelState =
  | { kind: 'idle' }
  | { kind: 'running'; operation: OperationName }
  | OperationCall
  | { kind: 'unreachable' }

/** 两个固定操作在界面上的名字；只说明“正在执行哪一个”，不代表任何执行目标。 */
const OPERATION_LABELS: Record<OperationName, string> = {
  start: '启动',
  stop: '停止',
}

/**
 * 结果反馈的类别。它只描述脚本调用本身：调用是否结束、成功还是失败，
 * 或者本次请求是否因“已有脚本调用在执行”而未被接受（忙碌）。
 */
type FeedbackKind = 'idle' | 'completed' | 'failed' | 'busy' | 'unreachable'

const TAB_GROUPS = {
  work: ['tasks', 'files', 'scheduler', 'console'],
  config: ['agent', 'suite', 'bot', 'trigger', 'config'],
} as const
const TAB_ORDER = [...TAB_GROUPS.work, ...TAB_GROUPS.config]
type TabKey = (typeof TAB_ORDER)[number]
type NavigationGroup = keyof typeof TAB_GROUPS
const TAB_LABELS: Record<TabKey, string> = {
  tasks: 'task', files: 'dock', scheduler: 'scheduler', console: 'console',
  agent: 'agent', suite: 'suite', bot: 'bot', trigger: 'trigger', config: 'config',
}
const TAB_ICONS: Record<TabKey, string> = {
  tasks: ENTITY_ICON_PATHS.task,
  files: 'M3 6h7l2 2h9v12H3V6Z',
  scheduler: ENTITY_ICON_PATHS.map,
  console: 'M3.5 3h17A1.5 1.5 0 0 1 22 4.5v15a1.5 1.5 0 0 1-1.5 1.5h-17A1.5 1.5 0 0 1 2 19.5v-15A1.5 1.5 0 0 1 3.5 3ZM2 8h20M6 12l3 3-3 3M12 18h5',
  agent: 'M13 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0ZM2 21v-2a7 6 0 0 1 14 0v2M16 5h6M17 9h5M19 13h3',
  suite: 'M3 8h18v12H3ZM8 8V4h8v4M3 13h7m4 0h7M10 11h4v5h-4Z',
  bot: ENTITY_ICON_PATHS.bot,
  trigger: 'M13 3 5 14h6l-1 7 9-11h-6l1-7Z',
  config: 'M5 3h10l4 4v14H5V3Zm10 0v4h4M8 11h8m-8 4h8m-8 3h5',
}

function groupForTab(tab: TabKey): NavigationGroup {
  return (TAB_GROUPS.work as readonly TabKey[]).includes(tab) ? 'work' : 'config'
}

type Feedback = {
  kind: FeedbackKind
  text: string
  /** 失败子类别（无法启动 / 失败退出）；只有失败反馈带这个标识。 */
  failure?: FailureKind
}

/**
 * Pi-Argonauts 主界面。
 *
 * `sessionFeed` 是注入给 `agent` 入口的数据源；不传时用空数据源（页面显示引导空态）。
 * 运行时由 `main.tsx` 注入真实 SSE 数据源；组件本身不依赖全局 `EventSource`，因此组件测试
 * 可以用假数据源直接驱动。
 */
export default function App({
  sessionFeed = EMPTY_SESSION_FEED,
  dockWatchFeed,
}: {
  sessionFeed?: SessionFeed
  dockWatchFeed?: DockWatchFeed
} = {}) {
  const [state, setState] = useState<PanelState>({ kind: 'idle' })
  const [historyAgentId, setHistoryAgentId] = useState(selectedHistoryAgentId)
  const [initialReader] = useState(selectedReaderLocation)
  const initialTab: TabKey = initialReader ? 'files' : historyAgentId !== null ? 'agent' : TAB_GROUPS.work[0]
  const [tab, setTab] = useState<TabKey>(initialTab)
  const [configSession] = useState(createConfigSession)
  const [consoleLaunchOpen, setConsoleLaunchOpen] = useState(false)
  const [consoleView, setConsoleView] = useState<'conversation' | 'history'>('conversation')
  const retiredConsoleRuns = useRef(new Set<string>())
  const [consoleState, setConsoleState] = useState<{ agents: ConsoleAgent[]; selectedId: string | null }>({ agents: [], selectedId: null })
  const [consoleDiscoveryError, setConsoleDiscoveryError] = useState<string>()
  const consoleActive = tab === 'console'
  const mobile = useIsMobile()
  const [drawer, setDrawer] = useState<'closed' | 'open' | 'closing'>('closed')
  const drawerOpen = mobile && drawer === 'open'
  const layout = mobile ? (drawer === 'closed' ? 'compact' : 'drawer') : 'expanded'
  const layoutToggle = useRef<HTMLButtonElement>(null)
  const group = groupForTab(tab)
  const lastTabs = useRef<Record<NavigationGroup, TabKey>>({
    work: TAB_GROUPS.work[0], config: TAB_GROUPS.config[0], [group]: tab,
  })
  const [serverOpen, setServerOpen] = useState(false)
  const [taskEditRequest, setTaskEditRequest] = useState<{ id: string } | null>(null)
  const [taskDetailRequest, setTaskDetailRequest] = useState<{ id: string }>()
  const [schedulerNavigationRequest, setSchedulerNavigationRequest] = useState<SchedulerNavigation>()
  const schedulerNavigationGuard = useRef<(() => boolean) | null>(null)
  const acceptedHash = useRef(window.location.hash)
  const touchStart = useRef<{ id: number; x: number; y: number; horizontal: boolean } | null>(null)
  const navigation = useRef<HTMLElement>(null)
  const navTrack = useRef<HTMLDivElement>(null)
  const navViewport = useRef<HTMLDivElement>(null)
  const schedulerTab = tab === 'scheduler' || tab === 'bot'
  const visibleTabs: readonly TabKey[] = layout === 'compact' ? TAB_GROUPS[group] : TAB_ORDER
  const appLayout = useRef<HTMLDivElement>(null)
  const conversationVisible = consoleActive && consoleView === 'conversation' && !serverOpen

  useEffect(() => {
    const viewport = window.visualViewport
    const element = appLayout.current
    if (!conversationVisible || !viewport || !element) return
    let frame: number | undefined
    let settled: number | undefined
    let height = 0
    let top = 0
    const update = () => {
      frame = undefined
      // Zoom must magnify the existing layout, not reflow it to the zoomed viewport.
      if (viewport.scale !== 1 || viewport.height <= 0) return
      const resized = height !== viewport.height
      if (resized) {
        height = viewport.height
        element.style.setProperty('--conversation-height', height + 'px')
      }
      if (top !== viewport.offsetTop) {
        top = viewport.offsetTop
        element.style.setProperty('--conversation-top', top + 'px')
      }
      if (resized && document.activeElement?.matches('.console-composer textarea')) {
        document.activeElement.scrollIntoView?.({ block: 'nearest' })
      }
    }
    const schedule = () => { frame ??= requestAnimationFrame(update) }
    const keyboardChanged = (event: FocusEvent) => {
      if (!(event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLInputElement)) return
      // WebKit may finish updating the viewport after the last keyboard event.
      schedule()
      window.clearTimeout(settled)
      settled = window.setTimeout(schedule, 500)
    }
    update()
    viewport.addEventListener('resize', schedule)
    viewport.addEventListener('scroll', schedule)
    window.addEventListener('resize', schedule)
    window.addEventListener('pageshow', schedule)
    element.addEventListener('focusin', keyboardChanged)
    element.addEventListener('focusout', keyboardChanged)
    return () => {
      viewport.removeEventListener('resize', schedule)
      viewport.removeEventListener('scroll', schedule)
      window.removeEventListener('resize', schedule)
      window.removeEventListener('pageshow', schedule)
      element.removeEventListener('focusin', keyboardChanged)
      element.removeEventListener('focusout', keyboardChanged)
      if (frame !== undefined) cancelAnimationFrame(frame)
      window.clearTimeout(settled)
      element.style.removeProperty('--conversation-height')
      element.style.removeProperty('--conversation-top')
    }
  }, [conversationVisible])

  useLayoutEffect(() => {
    if (!mobile || serverOpen) setDrawer('closed')
    cancelSwipe()
  }, [mobile, serverOpen])

  useEffect(() => {
    if (!drawerOpen) return
    tabRefs.current[tab]?.focus({ preventScroll: true })
  }, [drawerOpen, tab])

  function dismissDrawer() {
    setDrawer(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'closed' : 'closing')
    layoutToggle.current?.focus({ preventScroll: true })
  }

  function selectTab(next: TabKey, guarded = true) {
    if (next !== tab && guarded && schedulerTab && schedulerNavigationGuard.current?.() === false) return false
    lastTabs.current[groupForTab(next)] = next
    setTab(next)
    return true
  }

  useEffect(() => {
    if (!consoleActive) return
    let current = true
    void fetchActiveConsoleAgents().then(result => {
      if (!current) return
      setConsoleDiscoveryError(result.kind === 'rejected' ? result.message : result.kind === 'unreachable' ? '无法读取活动 Console Agent。' : undefined)
      if (result.kind !== 'ok') return
      setConsoleState(state => {
        const existing = new Set(state.agents.map(agent => agent.agentId))
        const additions = result.value.agents.filter(agent => !existing.has(agent.agentId) && !retiredConsoleRuns.current.has(agent.runId))
        if (additions.length === 0) return state
        return { agents: [...state.agents, ...additions], selectedId: state.selectedId ?? additions[0].agentId }
      })
    })
    return () => { current = false }
  }, [consoleActive])

  function openConsoleAgent(agent: ConsoleAgent) {
    if (retiredConsoleRuns.current.has(agent.runId)) return
    setConsoleState(current => {
      if (retiredConsoleRuns.current.has(agent.runId)) return current
      const existing = current.agents.find(item => item.agentId === agent.agentId)
      if (existing?.runId === agent.runId) {
        return current.selectedId === agent.agentId ? current : { ...current, selectedId: agent.agentId }
      }
      return {
        agents: existing ? current.agents.map(item => item === existing ? agent : item) : [...current.agents, agent],
        selectedId: agent.agentId,
      }
    })
    setConsoleView('conversation')
    selectTab('console', false)
  }

  const removeConsoleRun = useCallback((agentId: string, runId: string) => {
    retiredConsoleRuns.current.add(runId)
    setConsoleState(current => {
      const index = current.agents.findIndex(agent => agent.agentId === agentId && agent.runId === runId)
      if (index === -1) return current
      const adjacent = current.agents[index + 1] ?? current.agents[index - 1]
      return {
        agents: current.agents.filter(agent => agent.runId !== runId),
        selectedId: current.selectedId === agentId ? adjacent?.agentId ?? null : current.selectedId,
      }
    })
  }, [])

  useEffect(() => {
    const navigate = () => {
      if (window.location.hash === acceptedHash.current) return
      const agentId = selectedHistoryAgentId()
      const routeTab = agentId !== null ? 'agent' : null
      if (routeTab !== null && !selectTab(routeTab)) {
        const url = new URL(window.location.href)
        url.hash = acceptedHash.current
        window.history.replaceState(window.history.state, '', url)
        return
      }
      acceptedHash.current = window.location.hash
      setHistoryAgentId(agentId)
      if (routeTab !== null) setServerOpen(false)
    }
    window.addEventListener('hashchange', navigate)
    return () => window.removeEventListener('hashchange', navigate)
  })

  function cancelSwipe() {
    const track = navTrack.current
    if (touchStart.current?.horizontal && track) {
      delete track.dataset.dragging
      track.style.removeProperty('--drag-offset')
    }
    touchStart.current = null
  }

  useEffect(() => {
    const nav = navigation.current
    if (!nav || layout !== 'compact') return
    function moveSwipe(event: TouchEvent) {
      const start = touchStart.current
      const track = navTrack.current
      if (!start || !track) return
      if (event.touches.length !== 1 || event.touches[0].identifier !== start.id) { cancelSwipe(); return }
      const dx = event.touches[0].clientX - start.x
      const dy = event.touches[0].clientY - start.y
      if (!start.horizontal) {
        if (Math.max(Math.abs(dx), Math.abs(dy)) < 8) return
        if (Math.abs(dx) <= Math.abs(dy) * 1.5) { cancelSwipe(); return }
        start.horizontal = true
        track.dataset.dragging = 'true'
      }
      // Claim only horizontal drags before Chrome starts a fling and consumes the next tap.
      if (event.cancelable) event.preventDefault()
      const width = navViewport.current?.clientWidth ?? 0
      const offset = group === 'work' ? Math.max(-width, Math.min(0, dx)) : Math.min(width, Math.max(0, dx))
      track.style.setProperty('--drag-offset', `${offset}px`)
    }
    nav.addEventListener('touchmove', moveSwipe, { passive: false })
    return () => nav.removeEventListener('touchmove', moveSwipe)
  }, [layout, group])

  function finishSwipe(event: ReactTouchEvent<HTMLElement>) {
    const start = touchStart.current
    cancelSwipe()
    if (!start?.horizontal || layout !== 'compact' || event.touches.length !== 0 || event.changedTouches.length !== 1) return
    if (event.cancelable) event.preventDefault()
    const end = event.changedTouches[0]
    const width = navViewport.current?.clientWidth ?? 0
    if (end.identifier !== start.id || width === 0) return
    const dx = end.clientX - start.x
    if ((group === 'work' && dx <= -width / 3) || (group === 'config' && dx >= width / 3)) {
      selectTab(lastTabs.current[group === 'work' ? 'config' : 'work'])
    }
  }
  const tabRefs = useRef<Partial<Record<TabKey, HTMLButtonElement | null>>>({})
  const serverBackRef = useRef<HTMLButtonElement>(null)
  const wasServerOpen = useRef(false)
  useEffect(() => {
    if (serverOpen) serverBackRef.current?.focus()
    else if (wasServerOpen.current) tabRefs.current[tab]?.focus()
    wasServerOpen.current = serverOpen
  }, [serverOpen, tab])
  // 关机流程整屏接管期间，底层“启动/停止”不可操作（关机本身与它们的执行状态无关）。
  const [shutdownTakeover, setShutdownTakeover] = useState(false)
  const interruptedDrawer = useRef(false)
  useLayoutEffect(() => {
    if (shutdownTakeover && drawerOpen) {
      interruptedDrawer.current = true
      setDrawer('closed')
    } else if (!shutdownTakeover && interruptedDrawer.current) {
      interruptedDrawer.current = false
      layoutToggle.current?.focus({ preventScroll: true })
    }
  }, [shutdownTakeover, drawerOpen])
  // 后端权威的关机状态与观察流健康度：与 agent 入口同一条观察流，因此同一次订阅就够。
  const { shutdown, connection } = useSessionFeedSnapshot(sessionFeed)

  function selectAdjacentTab(event: KeyboardEvent<HTMLDivElement>) {
    const index = visibleTabs.indexOf(tab)
    let nextIndex: number
    switch (event.key) {
      case 'ArrowDown':
      case 'ArrowRight':
        nextIndex = (index + 1) % visibleTabs.length
        break
      case 'ArrowUp':
      case 'ArrowLeft':
        nextIndex = (index - 1 + visibleTabs.length) % visibleTabs.length
        break
      case 'Home':
        nextIndex = 0
        break
      case 'End':
        nextIndex = visibleTabs.length - 1
        break
      default:
        return
    }

    // 方向键只属于顶层入口：阻止页面滚动，并同步选中态与焦点。
    event.preventDefault()
    const next = visibleTabs[nextIndex]
    if (selectTab(next)) tabRefs.current[next]?.focus()
  }

  async function submit(operation: OperationName) {
    setState({ kind: 'running', operation })
    try {
      setState(await runOperation(operation))
    } catch {
      // 请求没得到响应：不能把它当成脚本失败，也不能自动重试。
      setState({ kind: 'unreachable' })
    }
  }

  // 只有页面自己发起的请求还在进行中时才算执行中：这期间两个操作按钮一起禁用，
  // 执行中提示与请求结束后的结果反馈各自占一处，不互相覆盖成同一条反馈。
  const pending = state.kind === 'running' ? state.operation : null
  const feedback = feedbackFor(state)

  return (
    <div ref={appLayout} className="app-layout" data-layout={layout} data-group={group} data-drawer={layout === 'drawer' ? drawer : undefined}
      onKeyDown={event => { if (drawerOpen && event.key === 'Escape') dismissDrawer() }}>
      <header className="layout-header">
        <div className="layout-header-start">
          {mobile && !serverOpen && <button type="button" ref={layoutToggle} data-action="layout" aria-label={drawerOpen ? '收起导航' : '展开导航'} aria-expanded={drawerOpen} aria-controls="main-navigation" onClick={() => drawerOpen ? dismissDrawer() : setDrawer('open')}>
            <svg aria-hidden="true" viewBox="0 0 24 24"><path d="M4 5h16" /><path d="M4 12h16" /><path d="M4 19h16" /></svg>
          </button>}
          <p className="layout-brand">
            <svg aria-hidden="true" viewBox="0 0 18 24"><path d="M0 0h5v24H0z" /><path d="M7 4h5v20H7z" /><path d="M14 0h4v12h-4z" /></svg>
            <NierTitleText>Pi-Argonauts</NierTitleText>
          </p>
        </div>
        <div className="layout-header-actions" inert={drawerOpen}>
          <ChiefEntry onConsoleLaunched={openConsoleAgent} />
          <button type="button" data-action="server" data-testid={serverOpen ? 'server-back' : 'server-button'} ref={serverBackRef} onClick={() => { if (serverOpen) setServerOpen(false); else if (!schedulerTab || schedulerNavigationGuard.current?.() !== false) setServerOpen(true) }}>
            <svg aria-hidden="true" viewBox="0 0 24 24">{serverOpen
              ? <path d="M20 12H4m7-7-7 7 7 7" />
              : <><rect x="2" y="3" width="20" height="7" rx="2" /><rect x="2" y="14" width="20" height="7" rx="2" /><circle cx="6" cy="6.5" r="1" /><circle cx="6" cy="17.5" r="1" /></>}
            </svg>
            {serverOpen ? '返回' : 'server'}
          </button>
        </div>
        <div className="layout-light" aria-hidden="true" />
      </header>
      <div className="layout-shell">
        {layout === 'drawer' && <div className="layout-nav-backdrop" aria-hidden="true" onClick={dismissDrawer} />}
        <nav ref={navigation} id="main-navigation" className="layout-nav" hidden={serverOpen} aria-label="主导航" inert={drawer === 'closing'}
          onAnimationEnd={event => { if (drawer === 'closing' && event.target === event.currentTarget) setDrawer('closed') }}
          onTouchStart={(event) => { cancelSwipe(); const touch = event.touches[0]; touchStart.current = layout === 'compact' && event.touches.length === 1 ? { id: touch.identifier, x: touch.clientX, y: touch.clientY, horizontal: false } : null }}
          onTouchCancel={cancelSwipe} onTouchEnd={finishSwipe}>
          <div className="layout-nav-viewport" ref={navViewport}>
          <div role="tablist" aria-label="Pi-Argonauts 主界面分区" onKeyDown={selectAdjacentTab} className="layout-nav-track" ref={navTrack} style={layout === 'compact' ? { transform: `translateX(calc(${group === 'work' ? '0%' : '-100%'} + var(--drag-offset, 0px)))` } : undefined}>
            {(['work', 'config'] as const).map((navGroup) => <div key={navGroup} className="layout-nav-group" inert={layout === 'compact' && group !== navGroup} aria-hidden={layout === 'compact' && group !== navGroup ? true : undefined}>
              {TAB_GROUPS[navGroup].map((key) => <button key={key} type="button" role="tab" id={`tab-${key}`} className={tab === key ? 'layout-nav-item is-active' : 'layout-nav-item'} data-testid={`tab-${key}`} aria-selected={tab === key} aria-controls={key === 'bot' ? 'panel-scheduler' : `panel-${key}`} ref={(node) => { tabRefs.current[key] = node }} onClick={() => { if (selectTab(key) && drawerOpen) dismissDrawer() }}>
                <svg className="layout-nav-icon" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d={TAB_ICONS[key]} /></svg><span>{TAB_LABELS[key]}</span>
              </button>)}
            </div>)}
          </div>
          </div>
        </nav>
        <main inert={drawerOpen} className={!serverOpen && tab === 'console' && consoleView === 'conversation' ? 'panel panel--console layout-content' : !serverOpen && (tab === 'files' || tab === 'tasks' || tab === 'config' || (tab === 'console' && consoleView === 'history')) ? 'panel panel--wide layout-content' : 'panel layout-content'}>

      {/* 分区内容常驻、只切换可见性：切走再切回不会丢掉已提交操作的结果反馈，
          关机的整屏接管也不会被切 tab 打断。 */}
      <div id="panel-console" role="tabpanel" aria-labelledby="tab-console" className="tabpanel" hidden={serverOpen || tab !== 'console'}>
        <div className="console-page-heading">
        <button type="button" className="console-nav-return" aria-label="返回主导航" onClick={() => {
          appLayout.current?.scrollTo({ top: 0 })
          tabRefs.current.console?.focus({ preventScroll: true })
        }}>
          <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d="M4 5h16M6 15l6-6 6 6M12 9v12" /></svg>
        </button>
        {consoleActive && !serverOpen && <h1><NierTitleText>Console</NierTitleText></h1>}
        <div className="console-agent-tabs console-view-tabs" role="tablist" aria-label="Console 视图" onKeyDown={event => {
          if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return
          event.preventDefault()
          const next = event.key === 'Home' ? 'conversation' : event.key === 'End' ? 'history'
            : consoleView === 'conversation' ? 'history' : 'conversation'
          setConsoleView(next)
          document.getElementById('console-view-' + next)?.focus()
        }}>
          {(['conversation', 'history'] as const).map(view => <button key={view} type="button" role="tab" className="dock-dialog__cancel"
            id={'console-view-' + view} aria-selected={consoleView === view} aria-controls={'console-panel-' + view}
            tabIndex={consoleView === view ? 0 : -1} onClick={() => setConsoleView(view)}>
            {view === 'conversation' ? '对话' : '历史'}
          </button>)}
        </div>
        {consoleView === 'conversation' && <NierButton variant="primary" className="console-launch" onClick={() => setConsoleLaunchOpen(true)}>发起 Agent</NierButton>}
        </div>
        <div id="console-panel-conversation" role="tabpanel" aria-labelledby="console-view-conversation" hidden={consoleView !== 'conversation'}>
          {consoleDiscoveryError && <p role="alert">{consoleDiscoveryError}</p>}
          <ConsoleAgentWorkspace active={!serverOpen && tab === 'console' && consoleView === 'conversation'} agents={consoleState.agents} selectedId={consoleState.selectedId} onReleased={removeConsoleRun}
            onSelect={selectedId => setConsoleState(current => ({ ...current, selectedId }))} />
        </div>
        <div id="console-panel-history" role="tabpanel" aria-labelledby="console-view-history" hidden={consoleView !== 'history'}>
          <ConsoleAgentHistory active={!serverOpen && tab === 'console' && consoleView === 'history'} onResume={openConsoleAgent} />
        </div>
        {consoleLaunchOpen && <AgentLaunchDialog consoleOnly useTaskDefaultDock
          onConsoleLaunched={openConsoleAgent} onClose={() => setConsoleLaunchOpen(false)} />}
      </div>

      <div
        id="panel-agent"
        role="tabpanel"
        aria-labelledby="tab-agent"
        className="tabpanel"
        data-testid="panel-agent"
        hidden={serverOpen || tab !== 'agent'}
      >
        <AgentPanel feed={sessionFeed} historyAgentId={historyAgentId ?? undefined} onCloseHistoryLink={() => { window.location.hash = '' }} />
      </div>

      <div
        id="panel-tasks"
        role="tabpanel"
        aria-labelledby="tab-tasks"
        className="tabpanel"
        data-testid="panel-tasks"
        hidden={serverOpen || tab !== 'tasks'}
      >
        <TasksPanel onConsoleLaunched={openConsoleAgent} active={!serverOpen && tab === 'tasks'} editRequest={taskEditRequest} onEditRequestHandled={() => setTaskEditRequest(null)}
          detailRequest={taskDetailRequest}
          onNavigate={target => {
            setTaskEditRequest(null)
            setSchedulerNavigationRequest(target)
            selectTab(target.kind === 'bot' ? 'bot' : 'scheduler', false)
          }} />
      </div>

      <div id="panel-suite" role="tabpanel" aria-labelledby="tab-suite" className="tabpanel" hidden={serverOpen || tab !== 'suite'}>
        <SuitesPanel active={!serverOpen && tab === 'suite'} />
      </div>

      <div
        id="panel-files"
        role="tabpanel"
        aria-labelledby="tab-files"
        className="tabpanel"
        data-testid="panel-files"
        hidden={serverOpen || tab !== 'files'}
      >
        <DocksPanel onConsoleLaunched={openConsoleAgent} active={!serverOpen && tab === 'files'} watchFeed={dockWatchFeed} />
      </div>

      <div
        id="panel-scheduler"
        role="tabpanel"
        aria-labelledby={tab === 'bot' ? 'tab-bot' : 'tab-scheduler'}
        className="tabpanel"
        data-testid="panel-scheduler"
        hidden={serverOpen || !schedulerTab}
      >
        <SchedulerPanel onConsoleLaunched={openConsoleAgent} active={!serverOpen && schedulerTab} view={tab === 'bot' ? 'bot' : 'map'}
          navigationRequest={schedulerNavigationRequest}
          onNavigateTask={(id) => { setTaskEditRequest(null); setTaskDetailRequest({ id }); selectTab('tasks', false) }}
          onViewChange={(view) => { selectTab(view === 'bot' ? 'bot' : 'scheduler', false) }} navigationGuard={schedulerNavigationGuard}
          onTask={(id) => { if (selectTab('tasks')) setTaskEditRequest(id ? { id } : null) }}
          onDocks={() => { selectTab('files') }} />
      </div>

      <div id="panel-trigger" role="tabpanel" aria-labelledby="tab-trigger" className="tabpanel" hidden={serverOpen || tab !== 'trigger'}>
        <TriggerPanel active={tab === 'trigger'} />
      </div>

      <div id="panel-config" role="tabpanel" aria-labelledby="tab-config" className="tabpanel" tabIndex={0} hidden={serverOpen || tab !== 'config'}>
        {!serverOpen && tab === 'config' && <ConfigPanel session={configSession} />}
      </div>



      <section
        aria-labelledby="server-title"
        data-testid="server-page"
        hidden={!serverOpen}
      >
        <h1 id="server-title" className="nier-page-title"><NierTitleText>Server</NierTitleText></h1>
        <p className="scope-note">
          本页面只反馈脚本调用情况，不表示后台程序已经启动、已经就绪或已经彻底停止。
        </p>

        <div className="operations">
          <button
            type="button"
            className="operation"
            data-testid="start-button"
            onClick={() => submit('start')}
            disabled={pending !== null || shutdownTakeover}
          >
            启动
          </button>
          <button
            type="button"
            className="operation"
            data-testid="stop-button"
            onClick={() => submit('stop')}
            disabled={pending !== null || shutdownTakeover}
          >
            停止
          </button>
        </div>

        {pending !== null && (
          <p className="pending" data-testid="pending-hint" role="status">
            正在执行{OPERATION_LABELS[pending]}脚本……本次操作尚未结束。
          </p>
        )}

        {/* 结果反馈：只在请求结束后出现（执行中另由 pending 提示），因此与执行中提示不是同一类反馈。
            data-outcome 是机器可读的结果类别，data-failure 是失败子类别。 */}
        {feedback !== null && (
          <p
            className="status"
            data-testid="operation-result"
            data-outcome={feedback.kind}
            data-failure={feedback.failure}
            role="status"
          >
            {feedback.text}
          </p>
        )}
      </section>

      {/* 全局关机提醒不能位于 hidden 的内容页内；手动入口只在 server 页可见。 */}
      <ShutdownControl
        showButton={serverOpen}
        shutdown={shutdown}
        connection={connection}
        onTakeoverChange={setShutdownTakeover}
      />
        </main>
      </div>
    </div>
  )
}

/**
 * 结果反馈：把一次请求的归宿翻译成消费者可见的类别与文字。
 *
 * 只描述脚本调用本身——本次调用结束了没有、脚本执行成功还是失败、请求是否因忙碌未被接受；
 * 不推断也不声称后台程序或服务是否可用。
 *
 * 返回 `null` 表示请求尚未结束：此时页面只有执行中提示，没有结果反馈。
 */
function feedbackFor(state: PanelState): Feedback | null {
  switch (state.kind) {
    case 'idle':
      return { kind: 'idle', text: '尚未提交操作。' }
    case 'running':
      return null
    case 'ended':
      return endedFeedback(state.result)
    case 'unavailable':
      return { kind: 'failed', text: `${OPERATION_LABELS[state.operation]}操作未执行：${state.message}` }
    case 'busy': {
      const label = OPERATION_LABELS[state.operation]
      return {
        kind: 'busy',
        text: `${label}操作未执行：操作进行中，已有脚本调用正在执行。本页面不会自动重试，也不会在这次调用结束后补做。`,
      }
    }
    case 'unreachable':
      return { kind: 'unreachable', text: '无法确认本次调用结果：操作请求没有得到响应。' }
  }
}

/** 已结束的调用：按结果类别给出“执行完成”或“执行失败”，失败时再说明是哪一类失败。 */
function endedFeedback(result: OperationResult): Feedback {
  const label = OPERATION_LABELS[result.operation]

  if (result.outcome === 'completed') {
    return {
      kind: 'completed',
      text: `${label}脚本调用已结束：脚本执行完成（退出码 ${result.exitCode ?? '未知'}）。`,
    }
  }

  if (result.failure === 'not-started') {
    return {
      kind: 'failed',
      failure: 'not-started',
      text: `${label}脚本调用失败：脚本没能启动，本次调用没有执行脚本。`,
    }
  }

  return {
    kind: 'failed',
    failure: 'failed-exit',
    text:
      result.exitCode === null
        ? `${label}脚本调用失败：脚本已经结束，但没有取得退出码。`
        : `${label}脚本调用失败：脚本以退出码 ${result.exitCode} 结束。`,
  }
}
