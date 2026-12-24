import { useEffect, useRef, useState, type RefObject } from 'react'
import { EntityGroups, GroupButton } from '../app/entityGroups'
import { EntityLinkLabel } from '../app/EntityLinkLabel'
import { NierButton } from '../app/NierButton'
import { VisibilityFilter, WorkbenchHeading } from '../app/Workbench'
import { useSchedulerEditor } from './useSchedulerEditor'
import { MapCheck } from './maps/MapCheck'
import { MapGraph } from './maps/MapGraph'
import { NodePolicyIcons, nodePolicyLabel } from './maps/NodePolicyIcons'
import { FileFlow } from './maps/flow/FileFlow'
import { orderedMapNodeIds } from './maps/mapNodeOrder'
import { MapNodeDetails } from './maps/MapNodeDetails'
import { BotPreview } from './bots/BotPreview'
import { BotTargetSelect } from './bots/BotTargetSelect'
import { RunLaunchForm } from '../workflow/launch/RunLaunchForm'
import type { ConsoleAgent } from '../controllers/agentController'
import { MapRulesEditor } from './maps/MapRulesEditor'
import { EditableTitle } from '../app/EditableTitle'
import { fetchTasks, type TaskResult } from '../controllers/taskController'
import { BOT_TARGETS, botKind, loadBotDraft, saveBot, type Bot, type BotKind } from '../controllers/botController'
import { loadMapTitle, saveMapTitle } from '../controllers/schedulerController'
import './scheduler.css'
import './scheduler-workspace.css'

type MapTab = { kind: 'nodes'; retainedFlow?: number } | { kind: 'flow'; focusNode?: string; generation: number }
type DraftState = { dirty: boolean; busy: boolean }

const botSections = [...BOT_TARGETS, { kind: 'unbound', name: '未绑定' }] as const

function filterBots(bots: Bot[], { visibleOnly, group, search }: { visibleOnly: boolean; group: string; search: string }) {
  const sections: Record<BotKind | 'unbound', Bot[]> = { task: [], map: [], script: [], unbound: [] }
  const query = search.toLocaleLowerCase()
  let matched = 0
  for (const item of bots) {
    if (visibleOnly && !item.visible) continue
    if (group !== 'all' && (group === 'ungrouped' ? item.group != null : item.group !== group.slice(6))) continue
    if (query && !`${item.name} ${item.id} ${item.group ?? '未分组'}`.toLocaleLowerCase().includes(query)) continue
    sections[botKind(item) ?? 'unbound'].push(item)
    matched++
  }
  return { sections, matched }
}

function DeleteMenu({ target, disabled, onDelete }: { target: 'Map' | 'node'; disabled: boolean; onDelete: () => void }) {
  const label = target === 'Map' ? '更多 Map 操作' : '更多节点操作'
  return <details className="scheduler-more" onBlur={event => {
    if (!event.currentTarget.contains(event.relatedTarget)) event.currentTarget.open = false
  }} onKeyDown={event => {
    if (event.key !== 'Escape') return
    event.currentTarget.open = false
    event.currentTarget.querySelector('summary')?.focus()
  }}>
    <summary aria-label={label} title={label}>···</summary>
    <NierButton variant="danger" disabled={disabled} onClick={event => {
      const menu = event.currentTarget.closest('details')!
      menu.open = false
      menu.querySelector('summary')?.focus()
      onDelete()
    }}>删除 {target}</NierButton>
  </details>
}

export function SchedulerPanel({ active, view, onViewChange, navigationGuard, onTask, onDocks, navigationRequest, onNavigateTask, onConsoleLaunched }: { onConsoleLaunched: (agent: ConsoleAgent) => void; navigationRequest?: { kind: 'bot' | 'map'; id: string } | null; onNavigateTask?: (id: string) => void; active: boolean; view: 'bot' | 'map'; onViewChange: (view: 'bot' | 'map') => void; navigationGuard?: RefObject<(() => boolean) | null>; onTask: (id?: string) => void; onDocks: () => void }) {
  const botView = view === 'bot'
  const editorState = useSchedulerEditor({ active, view, onViewChange })
  const { listing, bots, file, preview, selectedId, botId, draft, editingBusy, editError, returnProblem, deleteMapTarget, deletingMap, deleteMapError,
    toggleBotVisibility, changeGroup, abandonDraft, discardForNavigation, navigateDefinition, selectNode, openBot, beginEdit, editDraft, submitDefinition, removeSelectedNode, removeBot, requestMapDeletion, closeMapDeletion, removeMap, refreshAll, togglePolicy, cancelPolicy } = editorState
  const renameContext = useRef({ active, view, file, botId, draft, editingBusy })
  const context = renameContext.current
  if (context.active !== active || context.view !== view || context.file !== file || context.botId !== botId || context.draft !== draft || context.editingBusy !== editingBusy) {
    renameContext.current = { active, view, file, botId, draft, editingBusy }
  }

  async function renameBot(item: Bot, name: string) {
    const owner = renameContext.current
    const current = () => renameContext.current === owner && owner.active && owner.view === 'bot' && owner.botId === item.id && !owner.draft && !owner.editingBusy
    const loaded = await loadBotDraft(item.id)
    if (!current()) return
    const content = JSON.parse(loaded.content)
    if (content.name !== item.name) throw new Error('Bot 名称已变化；请刷新后重新编辑。')
    await saveBot({ ...loaded, content: JSON.stringify({ ...content, name }, null, 2) })
    if (current()) refreshAll()
  }

  async function renameMap(name: string) {
    if (!file || preview?.kind !== 'ready') return
    const originalTitle = preview.map.title
    const owner = renameContext.current
    const current = () => renameContext.current === owner && owner.active && owner.view === 'map' && owner.file === file && !owner.draft && !owner.editingBusy
    const loaded = await loadMapTitle(file)
    if (!current()) return
    if (loaded.title !== originalTitle) throw new Error('Map 名称已变化；请刷新后重新编辑。')
    await saveMapTitle(file, { title: name, revision: loaded.revision })
    if (current()) refreshAll()
  }

  const [mapTab, setMapTab] = useState<MapTab>({ kind: 'nodes' })
  const flowView = mapTab.kind === 'flow'
  const mapTitle = useRef<DraftState>(null)
  const mapRules = useRef<DraftState>(null)
  const [launchOpen, setLaunchOpen] = useState(false)
  const [rulesOpen, setRulesOpen] = useState(false)
  const [taskLookup, setTaskLookup] = useState<TaskResult | null>(null)
  const handledNavigation = useRef<typeof navigationRequest>(null)
  const focusDestination = useRef(false)
  useEffect(() => {
    if (!active || !navigationRequest || handledNavigation.current === navigationRequest) return
    handledNavigation.current = navigationRequest
    followDefinition(navigationRequest)
  }, [active, navigationRequest])
  useEffect(() => {
    if (!active || !botView) return
    let cancelled = false
    setTaskLookup(null)
    void fetchTasks().then(result => { if (!cancelled) setTaskLookup(result) })
    return () => { cancelled = true }
  }, [active, botView])
  const [directoryOpen, setDirectoryOpen] = useState(false)
  const inspector = useRef<HTMLElement>(null)
  const editorHeading = useRef<HTMLHeadingElement>(null)
  const [filter, setFilter] = useState('')
  const [mapGroup, setMapGroup] = useState('all')
  const [botFilter, setBotFilter] = useState('')
  const [botGroup, setBotGroup] = useState('all')
  const [visibleOnly, setVisibleOnly] = useState(true)
  const botListPosition = useRef({ top: 0, button: null as HTMLButtonElement | null })
  const deleteMapDialog = useRef<HTMLDialogElement>(null)
  const cancelMapDeletion = useRef<HTMLButtonElement>(null)
  const directoryHeading = useRef<HTMLHeadingElement>(null)
  const schedulerRoot = useRef<HTMLElement>(null)
  const botHeading = useRef<HTMLHeadingElement>(null)
  const nodeButtons = useRef(new Map<string, HTMLButtonElement>())
  const previousDeleteTarget = useRef<string | null>(null)
  useEffect(() => {
    if (navigationGuard) navigationGuard.current = abandonDraft
    return () => { if (navigationGuard) navigationGuard.current = null }
  })
  useEffect(() => {
    const element = deleteMapDialog.current
    if (deleteMapTarget !== null && element !== null) {
      element.showModal()
      cancelMapDeletion.current?.focus()
    } else if (previousDeleteTarget.current !== null && file === null) {
      setLaunchOpen(false)
      directoryHeading.current?.focus()
    }
    previousDeleteTarget.current = deleteMapTarget
    return () => element?.close()
  }, [deleteMapTarget, file])

  useEffect(() => {
    // Internal Bot links move into their content; outer navigation keeps its own focus.
    if (botView && schedulerRoot.current?.contains(document.activeElement)) botHeading.current?.focus()
  }, [botView, botId])

  const editingNode = draft?.kind === 'node' && !draft.quick
  useEffect(() => {
    if (!active || botView) return
    if (editingNode) editorHeading.current?.focus()
    else if (selectedId !== null && !flowView && window.matchMedia('(max-width: 1100px)').matches) inspector.current?.focus()
  }, [editingNode, selectedId, active, botView, flowView])

  const bot = bots.kind === 'ready' ? bots.bots.find((item) => item.id === botId) : undefined
  const botProblem = bots.kind === 'ready' ? bots.problems?.find((item) => item.bot_id === botId) : undefined
  const map = preview?.kind === 'ready' ? preview.map : null
  const busy = listing.kind === 'loading' || bots.kind === 'loading' || preview?.kind === 'loading'
  const mapGroups = listing.kind === 'ready' ? [...new Set(Object.values(listing.groups ?? {}))].sort() : []
  const visibleFiles = listing.kind === 'ready'
    ? listing.files.filter((name) => (mapGroup === 'all' || (mapGroup === 'ungrouped' ? listing.groups?.[name] == null : listing.groups?.[name] === mapGroup.slice(6)))
      && `${listing.titles?.[name] ?? ''} ${name} ${listing.groups?.[name] ?? '未分组'}`.toLocaleLowerCase().includes(filter.toLocaleLowerCase())) : []
  const botGroups = bots.kind === 'ready' ? [...new Set(bots.bots.flatMap(item => item.group == null ? [] : [item.group]))].sort() : []
  const directory = botView && bots.kind === 'ready'
    ? filterBots(bots.bots, { visibleOnly, group: botGroup, search: botFilter }) : null
  const botDetailOpen = botId !== null || draft !== null
  useEffect(() => {
    if (!active || !focusDestination.current || busy) return
    const target = schedulerRoot.current?.querySelector<HTMLElement>(botView ? '[aria-label="Bot 预览"] h3' : '[aria-label="Map 预览"] h3')
    if (target) { target.tabIndex = -1; target.focus(); focusDestination.current = false }
  }, [active, botView, botId, file, busy])

  function returnToBotList() {
    if (!abandonDraft()) return
    openBot(null)
    requestAnimationFrame(() => {
      botListPosition.current.button?.focus({ preventScroll: true })
      window.scrollTo({ top: botListPosition.current.top })
    })
  }
  const botProblems: Record<string, string> = Object.create(null)
  if (map && bots.kind === 'ready') {
    const available = new Set(bots.bots.map((bot) => bot.id))
    for (const [id, node] of Object.entries(map.nodes)) {
      const problem = bots.problems?.find((problem) => problem.bot_id === node.bot_id)
      if (problem) botProblems[id] = `共享 Bot ${node.bot_id}：${problem.message}`
      else if (!available.has(node.bot_id)) botProblems[id] = `缺失共享 Bot：${node.bot_id}`
    }
  }

  function selectMapTab(next: MapTab['kind'], focusNode?: string) {
    if (next === mapTab.kind || preview?.kind !== 'ready') return
    if (next === 'flow') {
      if (mapTitle.current?.busy || mapRules.current?.busy) return
      if ((mapTitle.current?.dirty || mapRules.current?.dirty) && !window.confirm('放弃尚未保存的 Map 修改？')) return
      if (!abandonDraft()) return
      setRulesOpen(false)
      setMapTab({ kind: 'flow', focusNode, generation: preview.generation })
    } else {
      setMapTab({ kind: 'nodes', retainedFlow: preview.generation })
    }
    document.getElementById(`scheduler-tab-${next}`)?.focus()
  }

  function selectFile(name: string) {
    if (editorState.selectFile(name)) { setLaunchOpen(false); setRulesOpen(false); setDirectoryOpen(false) }
  }

  function followDefinition(target: { kind: 'bot' | 'map'; id: string }) {
    if (!discardForNavigation()) return
    setLaunchOpen(false); setRulesOpen(false); setDirectoryOpen(false)
    if (target.kind === 'bot') { setBotFilter(''); setBotGroup('all') }
    else { setFilter(''); setMapGroup('all') }
    focusDestination.current = true
    navigateDefinition(target)
  }

  function targetLink(item: Bot) {
    if (item.script != null) return <span className="scheduler-target">TypeScript 脚本：{item.script}；仅在 Map 节点执行，不发起 Agent。</span>
    const mapTarget = item.map_file != null
    const id = mapTarget ? item.map_file : item.task_id
    if (!id) return <span className="scheduler-target">执行目标：未绑定</span>
    const ready = mapTarget ? listing.kind === 'ready' : taskLookup?.kind === 'ok'
    const name = mapTarget
      ? listing.kind === 'ready' && listing.files.includes(id) ? listing.titles?.[id] || id : null
      : taskLookup?.kind === 'ok' ? taskLookup.tasks.find(task => task.id === id)?.name : null
    const loading = mapTarget ? listing.kind === 'loading' : taskLookup === null
    const label = name ?? (loading ? '正在读取…' : ready ? `目标不存在（${id}）` : '读取失败')
    const destination = `${mapTarget ? 'Scheduler / Map' : 'Task'}：${label}`
    return <button type="button" className="scheduler-target" title={`打开 ${destination}`} aria-label={`打开 ${destination}`} disabled={editingBusy || !ready || name == null || (!mapTarget && !onNavigateTask)} onClick={() => {
      if (mapTarget) followDefinition({ kind: 'map', id })
      else if (discardForNavigation()) { setLaunchOpen(false); setRulesOpen(false); onNavigateTask?.(id) }
    }}><EntityLinkLabel kind={mapTarget ? 'map' : 'task'} name={label} /></button>
  }

  function associatedBot(name: string) {
    const matches = bots.kind === 'ready' ? bots.bots.filter(item => item.map_file === name) : []
    if (bots.kind === 'ready' && !matches.length) return null
    const label = bots.kind !== 'ready' ? bots.kind === 'loading' ? '正在读取 Bot…' : 'Bot 读取失败'
      : matches.length > 1 ? '关联冲突' : matches[0].name
    return <button type="button" className="scheduler-associated-bot" title={matches.length === 1 ? `打开 Bot：${label}` : label} aria-label={matches.length === 1 ? `打开 Bot：${label}` : label} disabled={editingBusy || matches.length !== 1} onClick={() => followDefinition({ kind: 'bot', id: matches[0].id })}><EntityLinkLabel kind="bot" name={label} /></button>
  }

  function selectRelatedNode(id: string) {
    selectNode(id)
    if (!window.matchMedia('(max-width: 1100px)').matches) nodeButtons.current.get(id)?.focus()
  }

  function closeNode() {
    if (!abandonDraft()) return
    const id = selectedId
    selectNode(null)
    requestAnimationFrame(() => { if (id) nodeButtons.current.get(id)?.focus() })
  }

  const editor = draft && !draft.quick && <form className="scheduler-editor" aria-label={draft.kind === 'node' ? 'node 编辑' : 'Bot 编辑'} onFocusCapture={event => {
    if (event.target.matches('input:focus-visible, textarea:focus-visible, select:focus-visible, summary:focus-visible, .scheduler-node-content button:focus-visible')) {
      event.target.scrollIntoView?.({ block: 'center', inline: 'nearest' })
    }
  }} onSubmit={(event) => { event.preventDefault(); void submitDefinition() }}>
    <div className="scheduler-section-heading"><h3 ref={editorHeading} tabIndex={-1}>{draft.create ? '新增' : '修改'}{draft.kind === 'node' ? ' node' : ' Bot'}</h3><span>保存后生效</span></div>
    {draft.kind === 'Bot' && !draft.create && bot && bots.kind === 'ready' && <GroupButton name={bot.name} group={bot.group} names={bots.bots.map(item => item.group)} disabled={editingBusy} onSave={group => changeGroup('bots', bot.id, group)} />}
    {draft.kind === 'Bot' && <label>Bot ID<input value={draft.id} readOnly={!draft.create} disabled={editingBusy} onChange={(event) => editDraft({ id: event.target.value })} /></label>}
    {draft.kind === 'node' && map && draft.settings && <MapNodeDetails key={`${draft.file}:${draft.initialId}`} map={map} nodeId={draft.id} catalog={bots.kind === 'ready' ? bots : undefined} onSelect={selectRelatedNode} edit={{ content: draft.content, settings: draft.settings, create: draft.create, disabled: editingBusy, onContentChange: content => editDraft({ content }), onSettingsChange: settings => editDraft({ settings }), onIdChange: id => editDraft({ id }) }} />}
    <details className="scheduler-format-help"><summary>字段格式与保存约束</summary><p>内容不含顶层 id；身份由独立 ID 决定。保存期间请勿用外部编辑器修改定义。</p>
    <p>{draft.kind === 'node' ? 'node ID 独立填写。dock、auto_approved、auto_close、end_node 使用独立控件。内容 JSON 必填 title、bot_id、input_message（字符串，可为空）和 blocked_by（前置节点 ID 数组）。inputs 把本地输入名映射到变量，例如 {"draft":"document"}。outputs 把新成果名映射到变量，例如 {"summary":"review_summary"}。原地修改无需再声明成果。子 Map 使用它的公开名。文件交接不改变 blocked_by。保存后可点击「检查」核对变量与依赖。' : 'Bot 必须填写 name、when、description、input_rule、output_rule；四个说明字段允许空文本。可未绑定，或只填写 task_id（普通 normal Task）、map_file（Map 文件名）与 script（scripts 目录内相对 .ts 路径）之一，三者互斥。Map 型调用节点填写 manager_task_id（manager Task）；Bot 不固化 manager。脚本使用命名文件材料，node.input_message 可为空，不绑定普通 Task 或 manager Task；仅允许自动批准、成功后自动报告、无自动关闭。不复制 Task、Map 或 Agent。'} 不支持 schema_version 或旧格式字段。</p></details>
    {draft.kind === 'Bot' && <BotTargetSelect content={draft.content} disabled={editingBusy} onChange={content => editDraft({ content })} />}
    {draft.kind === 'Bot' && <><label htmlFor="definition-content-json">Bot 内容 JSON</label><textarea id="definition-content-json" aria-label="Bot 内容 JSON" spellCheck={false} value={draft.content} disabled={editingBusy} onChange={(event) => editDraft({ content: event.target.value })} /></>}
    <div className="scheduler-actions work-actions">
      <NierButton type="submit" variant="primary" disabled={editingBusy}>保存 {draft.kind}</NierButton>
      <NierButton disabled={editingBusy} onClick={abandonDraft}>{draft.kind === 'Bot' ? '取消编辑' : '放弃编辑'}</NierButton>
      {draft.kind === 'node' && <NierButton disabled={editingBusy} onClick={closeNode}>返回 Map</NierButton>}
    </div>
  </form>

  const refreshButton = <NierButton variant="quiet" disabled={busy || editingBusy} onClick={refreshAll}>刷新全部</NierButton>

  const mapActions = file && <div className="work-actions scheduler-map-actions" role="group" aria-label="Map 操作">
    {map && !flowView && <GroupButton name={map.title} group={map.group} names={listing.kind === 'ready' ? Object.values(listing.groups ?? {}) : []} disabled={editingBusy} onSave={group => changeGroup('maps', file, group)} />}
    {!draft && <>
      {!editingBusy && !rulesOpen && <MapCheck key={file} file={file} />}
      {!flowView && <>
        {map && <NierButton variant="quiet" aria-label="编辑 Map 公开规则" disabled={editingBusy || rulesOpen} onClick={() => setRulesOpen(true)}>编辑规则</NierButton>}
        <DeleteMenu target="Map" disabled={editingBusy || deletingMap || rulesOpen} onDelete={requestMapDeletion} />
      </>}
      {map && <NierButton variant="primary" className="scheduler-execution-button" aria-haspopup="dialog" disabled={editingBusy || rulesOpen} onClick={() => setLaunchOpen(true)}>发起 Map</NierButton>}
    </>}
  </div>

  return <section ref={schedulerRoot} className={`workbench scheduler${!botView ? ' scheduler-workspace' : ''}`} aria-label={botView ? 'Bot 目录' : 'Map 目录'} data-node-open={!flowView && (selectedId !== null || draft?.kind === 'node') ? 'true' : undefined} data-directory-open={directoryOpen || file === null ? 'true' : undefined}>
    {botView ? <WorkbenchHeading title="Bot" headingRef={botHeading} description="管理共享 Bot 的执行目标与输入输出规则。">
      {!draft && <NierButton variant={botDetailOpen ? 'secondary' : 'primary'} disabled={editingBusy} onClick={() => void beginEdit(null)}>新增 Bot</NierButton>}
      {refreshButton}
    </WorkbenchHeading> : <WorkbenchHeading title="Scheduler" description="Map 定义与节点编排。">
      <NierButton className="scheduler-directory-toggle" aria-expanded={directoryOpen || file === null} aria-controls="scheduler-map-directory" onClick={() => setDirectoryOpen(value => !value)}>Map 目录</NierButton>
    </WorkbenchHeading>}
    {(listing.kind === 'loading' || bots.kind === 'loading') && <p role="status">正在读取工作定义……</p>}
    <div className="scheduler-notices">
      {returnProblem && <p role="alert">{returnProblem}</p>}
      {bots.kind === 'loading' && <p>正在读取共享 Bot 目录……</p>}
      {bots.kind === 'error' && <p role="alert" data-testid="scheduler-bot-error">{bots.message}</p>}
      {!botView && bots.kind === 'ready' && bots.bots.length === 0 && !bots.problems?.length && <p data-testid="scheduler-bot-empty">共享 Bot 目录没有 Bot JSON 文件。</p>}
      {(Object.keys(botProblems).length > 0 || (bots.kind === 'ready' && !!bots.problems?.length)) && <section aria-label="Bot 问题" className="scheduler-problems">
        <h3>Bot 问题</h3><ul>
          {bots.kind === 'ready' && bots.problems?.map((problem, index) => <li key={`file-${index}`}>{problem.message}</li>)}
          {Object.entries(botProblems).map(([id, message]) => <li key={id}>node {id}：{message}</li>)}
        </ul>
      </section>}
    </div>
    {botView ? <div className="scheduler-bot-page" data-detail-open={botDetailOpen}>
      {editError && <p role="alert">{editError}</p>}
      <div className="scheduler-bot-layout">
        <section aria-label="共享 Bot 列表" className="scheduler-bot-directory">
          <div className="work-filters">
            <label>筛选 Bot<input type="search" value={botFilter} onChange={(event) => setBotFilter(event.target.value)} placeholder="名称、ID 或组名" /></label>
            <label>分组<select value={botGroup} onChange={event => setBotGroup(event.target.value)}>
              <option value="all">全部分组</option>
              <option value="ungrouped">未分组</option>
              {botGroups.map(name => <option key={name} value={'group:' + name}>{name}</option>)}
              {botGroup.startsWith('group:') && !botGroups.includes(botGroup.slice(6)) && <option value={botGroup}>{botGroup.slice(6)}（已无 Bot）</option>}
            </select></label>
            {bots.kind === 'ready' && directory && <VisibilityFilter entity="Bot" matched={directory.matched} total={bots.bots.length}
              visibleOnly={visibleOnly} onVisibilityChange={setVisibleOnly}
              hasOtherFilters={botFilter !== '' || botGroup !== 'all'}
              clearOtherFilters={() => { setBotFilter(''); setBotGroup('all') }} />}
          </div>
          {bots.kind === 'ready' && directory && <>
            {bots.bots.length === 0 && !bots.problems?.length && <p data-testid="scheduler-bot-empty">共享 Bot 目录没有 Bot JSON 文件。</p>}
            {bots.bots.length > 0 && directory.matched === 0 && <p>没有匹配的 Bot。清除筛选可查看全部。</p>}
            {botSections.map(({ kind, name }) => {
              const items = directory.sections[kind]
              if (!items.length) return null
              return <details key={kind} className="scheduler-bot-category" open>
                <summary>{name}<span>（{items.length}）</span></summary>
                <EntityGroups items={items} groupOf={item => item.group} listClass="work-options scheduler-map-list">{(item) => <li key={item.id}>
                  <button type="button" className="work-option" disabled={editingBusy} aria-pressed={botId === item.id} aria-label={`${item.name} · ${item.id}`} onClick={event => { botListPosition.current = { top: window.scrollY, button: event.currentTarget }; openBot(item.id) }}><strong>{item.name}</strong><small title={item.id}>{item.id}</small></button>
                </li>}</EntityGroups>
              </details>
            })}
          </>}
        </section>
        <div className="work-detail scheduler-bot-main">
          {botDetailOpen && <NierButton className="scheduler-bot-back" disabled={editingBusy} onClick={returnToBotList}>← 返回 Bot 列表</NierButton>}
          {draft ? editor : botId === null ? <div className="scheduler-placeholder"><h3>选择一个 Bot</h3><p>从左侧列表选择 Bot，分别阅读 when、description、input_rule 与 output_rule。</p></div> : <>
            {bot && !botProblem && <div className="scheduler-actions work-actions"><GroupButton name={bot.name} group={bot.group} names={bots.kind === 'ready' ? bots.bots.map(item => item.group) : []} disabled={editingBusy} onSave={group => changeGroup('bots', bot.id, group)} /><NierButton variant="primary" disabled={editingBusy} onClick={() => void beginEdit(bot.id)}>编辑 Bot</NierButton><NierButton variant="danger" className="work-delete" disabled={editingBusy} onClick={() => void removeBot()}>删除 Bot</NierButton></div>}
            <section aria-label="Bot 预览" className="scheduler-details">
              {bots.kind === 'ready' && (botProblem
                ? <p role="alert">共享 Bot {botId}：{botProblem.message}</p>
                : bot ? <BotPreview key={bot.id} bot={bot} target={targetLink(bot)} active={active && botView && !draft} disabled={editingBusy} onToggleVisibility={toggleBotVisibility} onRename={name => renameBot(bot, name)} /> : <p role="alert">缺失共享 Bot：{botId}</p>)}
            </section>
          </>}
        </div>
      </div>
    </div> : <div className="scheduler-layout">
      <aside id="scheduler-map-directory" className="scheduler-directory" aria-label="Map 文件目录">
        <div className="scheduler-section-heading scheduler-directory-heading work-actions"><h3 ref={directoryHeading} tabIndex={-1}>Map 目录</h3>{listing.kind === 'ready' && <span>{listing.files.length} 个文件</span>}{refreshButton}</div>
        <div className="work-filters">
          <label>筛选 Map<input type="search" value={filter} onChange={(event) => setFilter(event.target.value)} placeholder="名称、文件名或组名" /></label>
          <label>分组<select value={mapGroup} onChange={event => setMapGroup(event.target.value)}>
            <option value="all">全部分组</option>
            <option value="ungrouped">未分组</option>
            {mapGroups.map(name => <option key={name} value={'group:' + name}>{name}</option>)}
            {mapGroup.startsWith('group:') && !mapGroups.includes(mapGroup.slice(6)) && <option value={mapGroup}>{mapGroup.slice(6)}（已无 Map）</option>}
          </select></label>
        </div>
        {listing.kind === 'loading' && <p>正在读取 Map 目录……</p>}
        {listing.kind === 'error' && <p role="alert" data-testid="scheduler-error">{listing.message}</p>}
        {listing.kind === 'ready' && (listing.files.length === 0
          ? <p data-testid="scheduler-empty">此目录没有 Map JSON 文件。</p>
          : <>
            <div className="scheduler-map-list-meta"><p className="scheduler-filter-count" role="status">显示 {visibleFiles.length} / {listing.files.length} 个 Map</p>{(filter || mapGroup !== 'all') && <button type="button" onClick={() => { setFilter(''); setMapGroup('all') }}>清除筛选</button>}</div>
            {visibleFiles.length === 0 && <p>没有匹配的 Map 文件。清除筛选可查看全部。</p>}
            <div data-testid="scheduler-map-list"><EntityGroups items={visibleFiles} groupOf={name => listing.groups?.[name]} listClass="work-options scheduler-map-list">{(name) => <li key={name}>
              <button type="button" className="work-option" data-map-file={name} aria-pressed={file === name} onClick={() => selectFile(name)}>{listing.titles?.[name]?.trim() ? listing.titles[name] : name}</button>
            </li>}</EntityGroups></div>
          </>)}
      </aside>
      <div className="scheduler-main">
        {editError && <p role="alert">{editError}</p>}
        {editingNode && !map && editor}
        {!map && mapActions}
        {launchOpen && file && <RunLaunchForm key={file} file={file} map={map ?? undefined} active={active && !draft}
          onConsoleLaunched={onConsoleLaunched} onClose={() => setLaunchOpen(false)}
          onNode={id => { setLaunchOpen(false); selectMapTab('nodes'); selectNode(id); void beginEdit(id, 'node') }}
          onBot={id => { setLaunchOpen(false); openBot(id); if (bots.kind === 'ready' && bots.bots.some(bot => bot.id === id)) void beginEdit(id, 'Bot') }}
          onTask={onTask} onDocks={onDocks} />}
        {file === null && <div className="scheduler-placeholder"><h3>选择一个 Map</h3><p>从目录中选择文件，阅读节点定义与前置依赖。</p></div>}
        {preview?.kind === 'loading' && <p role="status" className="scheduler-placeholder">正在读取 Map……</p>}
        {preview?.kind === 'error' && <div className="scheduler-placeholder"><h3 className="scheduler-text">{file}</h3><p role="alert">{preview.message}</p><p>可选择其他 Map；修复文件后点击刷新全部。</p></div>}
        {map && <section key={`preview:${file}`} aria-label="Map 预览" className="scheduler-map-workbench">
          <header className="scheduler-map-heading">
            <div className="scheduler-map-identity"><EditableTitle key={file} value={map.title} label="Map 显示名称" heading="h3" className="scheduler-text" active={active && !botView && !draft} disabled={flowView || editingBusy || draft !== null} draftState={mapTitle} onSave={renameMap} />
              <div className="scheduler-map-association"><span className="scheduler-filename">{file}</span>{file && associatedBot(file)}</div>
            </div>
            {mapActions}
            {map.description && <p className="scheduler-text scheduler-map-description">{map.description}</p>}
          </header>
          {rulesOpen && file && !draft && <MapRulesEditor key={file} file={file} draftState={mapRules} onClose={() => setRulesOpen(false)} onSaved={() => { setRulesOpen(false); refreshAll() }} />}
          <div className="scheduler-map-tabs" role="tablist" aria-label="Map 视图"
            onMouseDown={event => {
              // Keep the title input focused until the discard decision, before its blur cancels editing.
              if (mapTitle.current?.dirty) event.preventDefault()
            }}
            onKeyDown={event => {
              if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return
              event.preventDefault()
              selectMapTab(event.key === 'Home' ? 'nodes' : event.key === 'End' ? 'flow' : flowView ? 'nodes' : 'flow')
            }}>
            {(['nodes', 'flow'] as const).map(tab => <button key={tab} type="button" role="tab" id={`scheduler-tab-${tab}`}
              aria-selected={mapTab.kind === tab} aria-controls={`scheduler-panel-${tab}`} tabIndex={mapTab.kind === tab ? 0 : -1}
              onClick={() => selectMapTab(tab)}>{tab === 'nodes' ? '节点视图' : '文件流转'}</button>)}
          </div>
          <div role="tabpanel" id="scheduler-panel-nodes" aria-labelledby="scheduler-tab-nodes" hidden={flowView} className="scheduler-reading">
            <MapGraph map={map} selectedId={selectedId} onSelect={selectNode} botProblems={botProblems} />
            <div className="scheduler-outline">
              <div className="scheduler-section-heading"><h4>节点列表 · {Object.keys(map.nodes).length}</h4>
                {!draft && <NierButton aria-label="新增 node" variant="quiet" disabled={editingBusy || rulesOpen} onClick={() => void beginEdit(null, 'node')}>＋ 新增节点</NierButton>}</div>
              <section aria-label="节点列表">
              {Object.keys(map.nodes).length === 0 && <p>此 Map 没有 node。</p>}
              <ul className="work-options scheduler-node-list">{orderedMapNodeIds(map).map(id => {
                const node = map.nodes[id]
                return <li key={id}>
                <button type="button" className="work-option" ref={(element) => { if (element) nodeButtons.current.set(id, element); else nodeButtons.current.delete(id) }}
                  aria-label={`${node.title} ${id}`} aria-description={nodePolicyLabel(node)} aria-pressed={selectedId === id} onClick={() => selectNode(id)}>
                  <span className="scheduler-node-summary"><strong>{node.title}</strong><span className="scheduler-node-id">{id}</span>
                    {botProblems[id] && <span className="scheduler-node-warning">{botProblems[id]}</span>}
                  </span><NodePolicyIcons node={node} />
                </button>
              </li>})}</ul>
              </section>
            </div>
            <aside className="scheduler-inspector" ref={inspector} tabIndex={-1} aria-label="节点检查器">
              {editingNode ? editor : selectedId !== null && Object.hasOwn(map.nodes, selectedId) ?
                <MapNodeDetails key={`${file}:${selectedId}`} map={map} nodeId={selectedId} onSelect={selectRelatedNode} catalog={bots.kind === 'ready' ? bots : undefined}
                  quick={{ settings: draft?.settings ?? undefined, busy: editingBusy || rulesOpen, onToggle: togglePolicy, onSave: submitDefinition, onCancel: cancelPolicy }}
                  onFlow={() => selectMapTab('flow', selectedId)}
                  actions={<div className="work-actions scheduler-node-actions">
                    {!draft && <>
                      <NierButton variant="quiet" aria-label="修改 node" disabled={editingBusy || rulesOpen} onClick={() => void beginEdit(selectedId, 'node')}>编辑</NierButton>
                      <DeleteMenu target="node" disabled={editingBusy || rulesOpen} onDelete={removeSelectedNode} />
                    </>}
                    <NierButton variant="quiet" disabled={editingBusy} aria-label="关闭节点详情" title="返回 Map" onClick={closeNode}>×</NierButton>
                  </div>} />
                : <div className="scheduler-placeholder">选择节点，查看输入消息和固定指示</div>}
            </aside>
          </div>
          <div role="tabpanel" id="scheduler-panel-flow" aria-labelledby="scheduler-tab-flow" hidden={!flowView}>
            {preview?.kind === 'ready' && file && bots.kind === 'ready' && (mapTab.kind === 'flow' || mapTab.retainedFlow === preview.generation) &&
              <FileFlow key={preview.generation} file={file} map={map} catalog={bots}
                focusNode={mapTab.kind === 'flow' && mapTab.generation === preview.generation ? mapTab.focusNode : undefined} />}
            {bots.kind === 'error' && <p role="alert">共享 Bot 目录读取失败，无法显示文件流转。请刷新全部。</p>}
          </div>
        </section>}
      </div>
    </div>}
    {deleteMapTarget !== null && <dialog ref={deleteMapDialog} className="dock-dialog scheduler-map-delete-dialog" data-testid="scheduler-map-delete-dialog"
      aria-modal="true" aria-labelledby="scheduler-map-delete-title" aria-describedby="scheduler-map-delete-description" aria-busy={deletingMap}
      onCancel={(event) => { event.preventDefault(); closeMapDeletion() }}>
      <h2 id="scheduler-map-delete-title" className="dock-dialog__title">删除 Map「{deleteMapTarget}」？</h2>
      <div id="scheduler-map-delete-description" className="dock-dialog__hint">
        <p>只删除此 Map 定义，不能撤销。关联 Run 及其冻结图仍可在 workflow 查看。</p>
        <p>不会停止 Agent，也不会删除共享 Bot、Task、对话历史或工作文件。</p>
      </div>
      {deleteMapError && <p role="alert">{deleteMapError}</p>}
      {deletingMap && <p role="status">正在删除，请勿重复提交……</p>}
      <div className="dock-dialog__actions">
        <NierButton variant="danger-confirm" disabled={deletingMap} onClick={() => void removeMap()}>删除 Map</NierButton>
        <NierButton ref={cancelMapDeletion} autoFocus disabled={deletingMap} onClick={closeMapDeletion}>取消</NierButton>
      </div>
    </dialog>}
  </section>
}
