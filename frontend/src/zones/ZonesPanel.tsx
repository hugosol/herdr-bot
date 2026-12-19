import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'

import { ChatCreationDialog } from '../chats/ChatCreationDialog'
import type { OrchestrateChat } from '../controllers/chatController'
import { InspectorHeading } from '../app/InspectorHeading'
import { NierButton } from '../app/NierButton'
import { NierTitleText } from '../app/NierTitleText'
import { GitAheadIndicator } from './git/GitAheadIndicator'
import { ZoneBrowser } from './browser/ZoneBrowser'
import {
  fetchZoneOverview,
  type ZoneSummary,
} from '../controllers/zoneGitController'
import { useZoneWatch } from './useZoneWatch'
import {
  createZone,
  fetchZones,
  registerZone,
  unregisterZone,
  type ZoneCreation,
  type ZoneRegistration,
  type ZoneResult,
} from '../controllers/zoneController'
import { zoneDisplayName } from './zoneDisplay'
import './zones.css'
import { replaceReaderLocation, selectedReaderLocation } from './reader/readerLocation'
import {
  describeWatchProblem,
  type ZoneWatchFeed,
} from './zoneWatch'

type Overview =
  | { kind: 'loading'; summaries: Map<string, ZoneSummary> | null }
  | { kind: 'ready'; summaries: Map<string, ZoneSummary> }
  | { kind: 'failed'; summaries: null; message: string }

type Feedback = {
  kind: 'success' | 'error'
  text: string
}

/** 把一次失败归一化成面向使用者的说明；未得到可用响应时明确说“无法确认”。 */
function describeFailure(result: ZoneResult, action: string): string {
  return result.kind === 'rejected'
    ? result.message
    : `无法确认 zone ${action}结果：请求没有得到可用响应。`
}

/**
 * zone 入口：zone 登记列表与文件浏览的入口。
 *
 * 路径指 herdr-bot 服务所在电脑上的目录，不是手机或浏览器所在设备；页面没有客户端文件选择器。
 * 每次进入这个顶层入口都重新读取后端列表，因此另一台设备新增的登记会在这里出现；登记成功
 * 只表示后端已经持久化，取消登记只移除登记项。
 */
export function ZonesPanel({
  active,
  watchFeed,
  onOrchestrateLaunched,
}: {
  onOrchestrateLaunched?: (chat: OrchestrateChat) => void
  active: boolean
  watchFeed?: ZoneWatchFeed
}) {
  const watch = useZoneWatch(watchFeed, active)
  const [zones, setZones] = useState<ZoneRegistration[] | null>(null)
  const [listFailure, setListFailure] = useState<string | null>(null)
  const [loading, setLoading] = useState(false)
  const [zoneId, setZoneId] = useState('')
  const [path, setPath] = useState('')
  const [name, setName] = useState('')
  const [dialog, setDialog] = useState<'register' | 'create' | null>(null)
  const [query, setQuery] = useState('')
  const [removeTarget, setRemoveTarget] = useState<ZoneRegistration | null>(null)
  const dialogRef = useRef<HTMLDialogElement>(null)
  const removeDialogRef = useRef<HTMLDialogElement>(null)

  useEffect(() => {
    const element = dialogRef.current
    if (dialog === null || element === null) return
    const trigger = document.activeElement as HTMLElement | null
    element.showModal()
    return () => { element.close(); trigger?.focus({ preventScroll: true }) }
  }, [dialog])

  useEffect(() => {
    const element = removeDialogRef.current
    if (removeTarget === null || element === null) return
    const trigger = document.activeElement as HTMLElement | null
    element.showModal()
    return () => { element.close(); if (trigger?.isConnected) trigger.focus({ preventScroll: true }) }
  }, [removeTarget])
  // 从这一行的 zone 打开发起 Chat 弹窗；弹窗自身负责 Task、名称预览与创建阶段。
  const [chatZone, setChatZone] = useState<string | null>(null)
  const [formError, setFormError] = useState<string | null>(null)
  const [creation, setCreation] = useState<ZoneCreation>({ available: false })
  const [pending, setPending] = useState<
    'register' | 'create' | `remove:${string}` | null
  >(null)
  const [feedback, setFeedback] = useState<Feedback | null>(null)
  // 当前进入的 zone；顶层 tab 往返期间保持，返回列表时才清除。
  const [openRegistration, setOpenZone] = useState<ZoneRegistration | null>(null)
  const openZone = openRegistration?.path ?? null
  const [initialReader, setInitialReader] = useState(selectedReaderLocation)
  const [restorePending, setRestorePending] = useState(initialReader !== null)
  const [listAttempt, setListAttempt] = useState(0)
  const listScroll = useRef(0)
  useEffect(() => {
    window.scrollTo({ top: openZone === null ? listScroll.current : 0 })
  }, [openZone])
  const [overview, setOverview] = useState<Overview>({ kind: 'loading', summaries: null })
  const overviewSequence = useRef(0)

  const loadOverview = useCallback(async () => {
    const sequence = overviewSequence.current + 1
    overviewSequence.current = sequence
    setOverview(current => current.kind === 'loading' ? current : {
      kind: 'loading', summaries: current.summaries,
    })
    const result = await fetchZoneOverview()
    if (overviewSequence.current !== sequence) return
    if (result.kind === 'ok') {
      setOverview({
        kind: 'ready',
        summaries: new Map(result.value.map((summary) => [summary.path, summary])),
      })
    } else {
      // 读取失败时清除旧角标：不能继续把上一次的计数显示成当前事实。
      setOverview({
        kind: 'failed',
        summaries: null,
        message: result.kind === 'rejected'
          ? result.message
          : '无法确认待提交数量：请求没有得到可用响应。',
      })
    }
  }, [])

  // 进入 zone 入口时读取后端共享列表；切走时取消尚未落地的读取结果。
  useEffect(() => {
    if (!active) return

    let cancelled = false
    setLoading(true)
    void fetchZones().then((result) => {
      if (cancelled) return
      setLoading(false)
      if (result.kind === 'ok') {
        setZones(result.zones)
        setCreation(result.creation)
        setListFailure(null)
      } else {
        setZones(null)
        setCreation({ available: false })
        setListFailure(describeFailure(result, '列表读取'))
      }
    })
    void loadOverview()
    return () => {
      cancelled = true
    }
  }, [active, loadOverview, listAttempt])

  useEffect(() => {
    if (!restorePending || initialReader === null || zones === null) return
    const registration = zones.find(zone => zone.id === initialReader.zoneId)
    if (registration === undefined) return
    setOpenZone(registration)
    setRestorePending(false)
  }, [restorePending, initialReader, zones])

  // 自动更新通知到达时只重读角标概览：事件已由后端按 zone 合并，页面不再自行节流。
  const watchRevision = watch.zones.reduce(
    (sum, entry) => sum + entry.generation,
    0,
  )
  useEffect(() => {
    if (!active || openZone !== null || watchRevision === 0) return
    void loadOverview()
  }, [active, openZone, watchRevision, loadOverview])

  function openDialog(kind: 'register' | 'create') {
    setDialog(kind)
    setPath('')
    setName('')
    setZoneId('')
    setFormError(null)
    setFeedback(null)
  }

  function closeDialog() {
    setDialog(null)
    setFormError(null)
    setPath('')
    setName('')
    setZoneId('')
  }

  async function submitRegister(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const candidate = path.trim()
    if (zoneId.trim() === '' || candidate === '') {
      setFormError('请填写稳定 zone ID 和服务器上的目录路径。')
      return
    }

    setPending('register')
    setFormError(null)
    const result = await registerZone(zoneId.trim(), candidate)
    setPending(null)
    if (result.kind === 'ok') {
      setZones(result.zones)
      setCreation(result.creation)
      setListFailure(null)
      setDialog(null)
      setPath('')
      setFeedback({ kind: 'success', text: `已登记：${zoneId.trim()} → ${candidate}` })
      void loadOverview()
    } else {
      setFormError(describeFailure(result, '登记'))
    }
  }

  async function submitCreate(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const candidate = name.trim()
    if (zoneId.trim() === '' || candidate === '') {
      setFormError('请填写稳定 zone ID 和新 zone 的名称。')
      return
    }

    setPending('create')
    setFormError(null)
    const result = await createZone(zoneId.trim(), candidate)
    setPending(null)
    if (result.kind === 'ok') {
      const createdPath = result.zones.find(
        (entry) => entry.id === zoneId.trim(),
      )?.path
      setZones(result.zones)
      setCreation(result.creation)
      setListFailure(null)
      setDialog(null)
      setName('')
      setZoneId('')
      setFeedback({
        kind: 'success',
        text: createdPath === undefined ? '已创建 zone。' : `已创建：${createdPath}`,
      })
      void loadOverview()
    } else {
      setFormError(describeFailure(result, '新建'))
    }
  }

  async function remove(registration: ZoneRegistration) {
    setPending(`remove:${registration.id}`)
    setFeedback(null)
    const result = await unregisterZone(registration.id)
    setPending(null)
    if (result.kind === 'ok') {
      setZones(result.zones)
      setCreation(result.creation)
      setListFailure(null)
      setFeedback({
        kind: 'success',
        text: `已取消登记：${registration.path}（目录与文件未删除）。`,
      })
      setRemoveTarget(null)
      void loadOverview()
    } else {
      setFeedback({ kind: 'error', text: describeFailure(result, '取消登记') })
    }
  }

  function badgeFor(path: string) {
    const summary = overview.summaries?.get(path)
    if (summary === undefined) {
      return overview.kind === 'loading'
        ? <span className="zone-item__placeholder" role="img" aria-label="正在读取 Git 状态" />
        : null
    }
    if (summary.error !== undefined) {
      return (
        <span
          className="zone-badge zone-badge--error"
          data-testid="zone-badge"
          role="img"
          aria-label={`待提交状态不可用：${summary.error}`}
          title={summary.error}
        >
          状态不可用
        </span>
      )
    }
    if (!summary.repository) return null
    return (
      <>
        <GitAheadIndicator sync={summary.sync} />
        {summary.pendingCount !== undefined && summary.pendingCount > 0 && (
          <span
            className="zone-badge"
            data-testid="zone-badge"
            data-conflict={summary.conflict ? 'true' : undefined}
            aria-label={`${summary.pendingCount} 项待提交${summary.conflict ? '，存在冲突' : ''}`}
            title={`${summary.pendingCount} 项待提交${summary.conflict ? '，存在冲突' : ''}`}
          >
            {summary.pendingCount}
          </span>
        )}
      </>
    )
  }

  // 列表上的监听问题只针对当前登记项：取消登记后残留的旧健康状态不应继续困扰页面。
  const registeredPaths = new Set((zones ?? []).map((registration) => registration.path))
  const failedWatch =
    watch.zones.find(
      (entry) => entry.health === 'error' && registeredPaths.has(entry.zone),
    ) ?? null
  const listProblem =
    zones === null || zones.length === 0
      ? null
      : describeWatchProblem(watch.connection, failedWatch, failedWatch?.zone)

  if (restorePending && initialReader !== null) {
    const error = listFailure ?? (zones !== null
      ? `zone ${initialReader.zoneId} 已取消登记，无法恢复 HTML 阅读。`
      : null)
    return (
      <section className="inspector" data-testid="reader-recovery">
        <InspectorHeading title="恢复 HTML 阅读" meta={<code>{initialReader.path}</code>} />
        {loading || error === null
          ? <p className="inspector-note" role="status">正在读取 zone……</p>
          : <p className="inspector-note" role="alert">{error}</p>}
        <div className="inspector-actions">
          <NierButton disabled={loading} onClick={() => setListAttempt(value => value + 1)}>重试</NierButton>
          <NierButton onClick={() => {
            replaceReaderLocation(null)
            setInitialReader(null)
            setRestorePending(false)
          }}>返回 zone</NierButton>
        </div>
      </section>
    )
  }

  if (openRegistration !== null) {
    const watchEntry =
      watch.zones.find((entry) => entry.zone === openZone) ?? null
    return (
      <section className="zones" data-testid="file-list">
        <ZoneBrowser
          key={openRegistration.id}
          zone={openRegistration.path}
          zoneId={openRegistration.id}
          initialReader={initialReader?.zoneId === openRegistration.id ? initialReader : undefined}
          active={active}
          watch={{
            entry: watchEntry,
            connection: watch.connection,
            generation: watchEntry?.generation ?? 0,
          }}
          onBack={() => {
            setOpenZone(null)
            setInitialReader(null)
            void loadOverview()
          }}
        />
      </section>
    )
  }

  const normalizedQuery = query.trim().toLocaleLowerCase()
  const visibleZones = (zones ?? []).filter((registration) =>
    `${registration.id} ${registration.path}`.toLocaleLowerCase().includes(normalizedQuery),
  )

  return (
    <section className="zones zones--register nier-form" data-testid="file-list" aria-labelledby="zone-title">
      <header className="nier-toolbar">
        <div>
          <h1 id="zone-title"><NierTitleText>Zone</NierTitleText></h1>
          <p className="zones__intro">服务器上的工作目录，连接文件、Git 与 Chat。</p>
        </div>
        <div className="nier-toolbar-actions">
          <NierButton
            data-testid="register-open"
            disabled={pending !== null}
            onClick={() => openDialog('register')}
          >
            登记已有目录
          </NierButton>
          <NierButton
            variant="primary"
            data-testid="create-open"
            disabled={
              pending !== null || zones === null || !creation.available
            }
            onClick={() => openDialog('create')}
          >
            新建 Zone
          </NierButton>
        </div>
      </header>

      {zones !== null && !creation.available && (
        <p className="zone-note" data-testid="create-unavailable" role="note">
          暂时无法新建 Zone。{creation.reason ?? '请在 Config 中检查 zones.create_parent_directory。'}
        </p>
      )}

      {listProblem !== null && (
        <p
          className="watch-warning"
          data-testid={listProblem.kind === 'listener' ? 'watch-error' : 'watch-stale'}
          role="alert"
        >
          {listProblem.text}
        </p>
      )}

      {feedback !== null && (
        <p
          className="zone-feedback"
          data-testid="zone-feedback"
          data-kind={feedback.kind}
          role={feedback.kind === 'error' ? 'alert' : 'status'}
        >
          {feedback.text}
        </p>
      )}

      <div className="nier-sheet zones__catalog">
        <div className="zones__toolbar">
          <h2 className="zones__heading">已登记的目录 <span className="zones__count">{zones === null ? '—' : `${visibleZones.length} / ${zones.length}`}</span></h2>
          <label className="zones__search">
            <span>查找 Zone</span>
            <input className="zone-form__input" type="search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="名称、ID 或路径" />
          </label>
        </div>

        {loading && zones === null && (
          <div className="zones__skeleton" data-testid="zone-loading" role="status" aria-label="正在读取 zone 登记列表……">
            <span />
            <span />
            <span />
          </div>
        )}

        {listFailure !== null && (
          <p className="zone-error" data-testid="zone-list-error" role="alert">
            {listFailure}
          </p>
        )}

        {overview.kind === 'failed' && zones !== null && zones.length > 0 && (
          <p className="zone-error" data-testid="zone-overview-error" role="alert">
            {overview.message}
          </p>
        )}

        {zones !== null &&
          (zones.length === 0 ? (
            <p className="zones__message" data-testid="zone-empty">
              尚未登记 Zone。登记服务器上的已有目录，或新建一个工作目录。
            </p>
          ) : (
            <ul className="zone-list" data-testid="zone-list">
              {visibleZones.length === 0 && <li className="zones__message">没有匹配的目录。<NierButton onClick={() => setQuery('')}>清除搜索</NierButton></li>}
              {visibleZones.map((registration) => (
                <li
                  key={registration.id}
                  className="zone-item"
                  data-testid="zone-item"
                  data-zone-path={registration.path}
                  data-zone-id={registration.id}
                >
                  {/* 稳定 ID 与服务器路径同时显示，手机无需依赖悬停辨认目录。 */}
                  <button
                    type="button"
                    className="zone-item__open"
                    aria-label={`浏览 ${registration.path}`}
                    title={registration.path}
                    data-testid="open-zone"
                    disabled={pending !== null}
                    onClick={() => { listScroll.current = window.scrollY; setOpenZone(registration) }}
                  >
                    <span className="zone-item__identity">
                      <span className="zone-item__name">{zoneDisplayName(registration.path)}</span>
                      <code>{registration.id}</code>
                      <span className="zone-item__path">{registration.path}</span>
                    </span>
                    <span className="zone-item__status">
                      {badgeFor(registration.path)}
                    </span>
                  </button>
                  <div className="zone-item__actions">
                    <NierButton
                      data-testid="zone-create-chat"
                      aria-label={`从 ${registration.path} 发起 Chat`}
                      title={`从 ${registration.path} 发起 Chat`}
                      disabled={pending !== null}
                      onClick={() => setChatZone(registration.id)}
                    >
                      发起 Chat
                    </NierButton>
                    <NierButton
                      variant="danger"
                      aria-label={`取消登记 ${registration.path}`}
                      title={`取消登记 ${registration.path}`}
                      disabled={pending !== null}
                      onClick={() => { setFeedback(null); setRemoveTarget(registration) }}
                    >
                      取消登记
                    </NierButton>
                  </div>
                </li>
              ))}
            </ul>
          ))}
      </div>

      {dialog === 'register' && (
        <dialog className="zone-modal--native nier-sheet" ref={dialogRef} aria-label="登记 zone" onCancel={(event) => { event.preventDefault(); if (pending === null) closeDialog() }}>
          <form
            className="zone-dialog nier-dialog"
            data-testid="register-dialog"
            aria-label="登记 zone"
            onSubmit={(event) => void submitRegister(event)}
          >
            <h2 className="zone-dialog__title">登记已有目录</h2>
            <p className="zone-dialog__hint">
              输入当前 server 上的绝对目录路径，并填写 Map 使用的稳定 ID。每台 server 独立登记；取消登记不会删除目录或文件。
            </p>
            <label className="zone-form__label" htmlFor="zone-id">zone ID</label>
            <input id="zone-id" data-testid="zone-id" className="zone-form__input" value={zoneId} onChange={event => setZoneId(event.target.value)} disabled={pending !== null} placeholder="namespace/name" aria-describedby="zone-id-help" />
            <p id="zone-id-help">填写唯一稳定 ID，建议 namespace/name；Map 与 Chat/Run 引用 ID，不引用本机路径。</p>
            <label className="zone-form__label" htmlFor="zone-path">
              服务器目录路径
            </label>
            <input
              id="zone-path"
              className="zone-form__input"
              data-testid="zone-path"
              type="text"
              value={path}
              onChange={(event) => setPath(event.target.value)}
              placeholder="C:\Projects\example"
              autoComplete="off"
              spellCheck={false}
              disabled={pending !== null}
            />
            {formError !== null && (
              <p
                className="zone-feedback"
                data-testid="zone-feedback"
                data-kind="error"
                role="alert"
              >
                {formError}
              </p>
            )}
            <div className="zone-dialog__actions">
              <NierButton
                data-testid="register-cancel"
                disabled={pending !== null}
                onClick={closeDialog}
              >
                取消
              </NierButton>
              <NierButton
                type="submit"
                variant="primary"
                data-testid="register-zone"
                disabled={pending !== null}
              >
                登记
              </NierButton>
            </div>
          </form>
        </dialog>
      )}

      {dialog === 'create' && (
        <dialog className="zone-modal--native nier-sheet" ref={dialogRef} aria-label="新增 zone" onCancel={(event) => { event.preventDefault(); if (pending === null) closeDialog() }}>
          <form
            className="zone-dialog nier-dialog"
            data-testid="create-dialog"
            aria-label="新增 zone"
            onSubmit={(event) => void submitCreate(event)}
          >
            <h2 className="zone-dialog__title">新增 zone</h2>
            <p className="zone-dialog__hint">
              将在{' '}
              <code>{creation.parentDirectory ?? '配置的父目录'}</code>{' '}
              下创建直接子目录，执行 git init 后加入登记列表。
            </p>
            <label className="zone-form__label" htmlFor="create-zone-id">zone ID</label>
            <input id="create-zone-id" data-testid="zone-id" className="zone-form__input" value={zoneId} onChange={event => setZoneId(event.target.value)} disabled={pending !== null} placeholder="namespace/name" />
            <p>填写唯一稳定 ID，建议 namespace/name；此 ID 创建后不可修改。</p>
            <label className="zone-form__label" htmlFor="zone-name">
              新 zone 名称
            </label>
            <input
              id="zone-name"
              className="zone-form__input"
              data-testid="create-name"
              type="text"
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="new-project"
              autoComplete="off"
              spellCheck={false}
              disabled={pending !== null}
            />
            {formError !== null && (
              <p
                className="zone-feedback"
                data-testid="zone-feedback"
                data-kind="error"
                role="alert"
              >
                {formError}
              </p>
            )}
            <div className="zone-dialog__actions">
              <NierButton
                data-testid="create-cancel"
                disabled={pending !== null}
                onClick={closeDialog}
              >
                取消
              </NierButton>
              <NierButton
                type="submit"
                variant="primary"
                data-testid="create-zone"
                disabled={pending !== null}
              >
                创建
              </NierButton>
            </div>
          </form>
        </dialog>
      )}

      {removeTarget !== null && (
        <dialog className="zone-modal--native nier-sheet" ref={removeDialogRef} aria-labelledby="zone-remove-title" onCancel={(event) => { event.preventDefault(); if (pending === null) setRemoveTarget(null) }}>
          <div className="zone-dialog nier-dialog">
            <h2 id="zone-remove-title" className="zone-dialog__title">取消登记？</h2>
            <p className="zone-dialog__hint">仅移除 {removeTarget.id} 的登记，不删除目录或文件。依赖此 ID 的操作需要重新登记后才能使用。</p>
            <p className="zone-item__path">{removeTarget.path}</p>
            {feedback?.kind === 'error' && <p role="alert" className="zone-error">{feedback.text}</p>}
            <div className="zone-dialog__actions">
              <NierButton disabled={pending !== null} onClick={() => setRemoveTarget(null)}>保留登记</NierButton>
              <NierButton variant="danger-confirm" disabled={pending !== null} onClick={() => void remove(removeTarget)}>{pending !== null ? '正在取消…' : '确认取消登记'}</NierButton>
            </div>
          </div>
        </dialog>
      )}

      {chatZone !== null && (
        <ChatCreationDialog zone={chatZone} onOrchestrateLaunched={onOrchestrateLaunched} onClose={() => setChatZone(null)} />
      )}
    </section>
  )
}
