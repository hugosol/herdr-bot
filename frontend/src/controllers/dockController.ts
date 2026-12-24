/**
 * Dock 登记接口客户端：页面与接口同源，请求地址直接使用相对路径。
 *
 * 登记列表由后端持久保存，电脑与手机读取同一份；页面不缓存列表，也不使用客户端文件选择器。
 */

/** 一个已登记的 Dock：稳定 ID 与服务器上的绝对目录绑定。 */
export type DockRegistration = {
  id: string
  path: string
}

/** 后端配置是否允许新建 Dock，以及创建父目录的展示值。 */
export type DockCreation = {
  available: boolean
  parentDirectory?: string
  reason?: string
}

/**
 * 一次 Dock 请求在页面一侧的可能归宿。
 *
 * - `ok`：后端返回了当前完整列表；只有这时才能更新界面或显示成功。
 * - `rejected`：后端给出了明确的失败类别与说明（非法路径、存储失败等）。
 * - `unreachable`：没有得到可用响应（网络中断或响应无法解析），不能当成成功或失败。
 */
export type DockResult =
  | ({ kind: 'ok' } & DockList)
  | ({ kind: 'rejected' } & DockError)
  | { kind: 'unreachable' }

export type DockList = { docks: DockRegistration[]; creation: DockCreation }
type DockError = { code: string; message: string; existingId?: string }

/** 单个登记项的形状检查。 */
function isDockRegistration(value: unknown): value is DockRegistration {
  return (
    typeof value === 'object' &&
    value !== null &&
    'id' in value &&
    typeof value.id === 'string' &&
    'path' in value &&
    typeof value.path === 'string'
  )
}

function isDockCreation(value: unknown): value is DockCreation {
  return (
    typeof value === 'object' &&
    value !== null &&
    'available' in value &&
    typeof value.available === 'boolean' &&
    (!('reason' in value) || typeof value.reason === 'string') &&
    (!('parentDirectory' in value) ||
      value.parentDirectory === undefined ||
      typeof value.parentDirectory === 'string')
  )
}

/** 列表响应的形状检查：形状不对的响应不能被当作成功。 */
function isDockList(
  value: unknown,
): value is { docks: DockRegistration[]; creation?: DockCreation } {
  if (typeof value !== 'object' || value === null || !('docks' in value)) {
    return false
  }
  if (!Array.isArray(value.docks) || !value.docks.every(isDockRegistration)) {
    return false
  }
  return !('creation' in value) || value.creation === undefined || isDockCreation(value.creation)
}

/** 明确失败响应的形状检查。 */
function isDockError(value: unknown): value is DockError {
  return (
    typeof value === 'object' &&
    value !== null &&
    'code' in value &&
    typeof value.code === 'string' &&
    'message' in value &&
    typeof value.message === 'string' &&
    (!('existingId' in value) || typeof value.existingId === 'string')
  )
}

/**
 * 发出一次 Dock 请求并归一化答复。
 *
 * 只有 HTTP 成功且响应形状正确才算 `ok`；明确的错误码与说明原样交给界面；
 * 其余情形（网络中断、非 JSON、形状不符）一律是 `unreachable`，不能显示成成功。
 */
async function dockRequest(
  input: RequestInfo | URL,
  init?: RequestInit,
): Promise<DockResult> {
  let response: Response
  try {
    response = await fetch(input, init)
  } catch {
    return { kind: 'unreachable' }
  }

  let payload: unknown
  try {
    payload = await response.json()
  } catch {
    payload = null
  }

  if (response.ok) {
    return isDockList(payload)
      ? {
          kind: 'ok',
          docks: payload.docks,
          creation: payload.creation ?? { available: false },
        }
      : { kind: 'unreachable' }
  }

  return isDockError(payload)
    ? { kind: 'rejected', code: payload.code, message: payload.message, existingId: payload.existingId }
    : { kind: 'unreachable' }
}

export function describeDockFailure(result: Exclude<DockResult, { kind: 'ok' }>, action: string): string {
  return result.kind === 'rejected'
    ? result.message
    : `无法确认 Dock ${action}结果：请求没有得到可用响应。`
}

/** 读取当前登记列表；每次进入文件列表都重新读取后端，不使用页面缓存。 */
export function fetchDocks(): Promise<DockResult> {
  return dockRequest('/api/docks')
}

function changeDocks(url: string, method: 'POST' | 'DELETE' | 'PUT', body: object) {
  return dockRequest(url, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
}

export function registerDock(id: string, path: string): Promise<DockResult> {
  return changeDocks('/api/docks', 'POST', { id, path })
}

export function createDock(id: string, name: string): Promise<DockResult> {
  return changeDocks('/api/docks/create', 'POST', { id, name })
}

export function unregisterDock(id: string): Promise<DockResult> {
  return changeDocks('/api/docks', 'DELETE', { id })
}

export function createWorktree(id: string, branch: string): Promise<DockResult> {
  return changeDocks('/api/docks/worktree', 'POST', { id, branch })
}

export function deleteWorktree({ id, path }: DockRegistration): Promise<DockResult> {
  return changeDocks('/api/docks/worktree', 'DELETE', { id, path })
}

export function saveDockOrder(ids: string[]): Promise<DockResult> {
  return changeDocks('/api/docks/order', 'PUT', { ids })
}
