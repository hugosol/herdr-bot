import { useCallback, useSyncExternalStore } from 'react'

import {
  EMPTY_DOCK_WATCH,
  type DockWatchFeed,
  type DockWatchSnapshot,
} from './dockWatch'

/**
 * 订阅自动更新数据源；只有 Dock 入口处于前台时才连接。
 *
 * 切到其它顶层 tab 时退订并回到空视图：重新进入 Dock 入口会重新连接并等待完整快照，
 * 不把上一次连接的健康状态当成当前事实；进入 Dock 时的即时读取仍由页面自己发起。
 */
export function useDockWatch(
  feed: DockWatchFeed | undefined,
  active: boolean,
): DockWatchSnapshot {
  const source = active && feed !== undefined ? feed : EMPTY_DOCK_WATCH
  const subscribe = useCallback(
    (onChange: () => void) => source.subscribe(onChange),
    [source],
  )
  const getSnapshot = useCallback(() => source.getSnapshot(), [source])
  return useSyncExternalStore(subscribe, getSnapshot)
}
