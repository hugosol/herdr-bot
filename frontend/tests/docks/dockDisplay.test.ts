// @vitest-environment node
import { describe, expect, it } from 'vitest'

import { dockDisplayName } from '../../src/docks/dockDisplay'

describe('dockDisplayName', () => {
  it('取 Dock ID 最后一个非空段，与 Agent 发起名称一致', () => {
    expect(dockDisplayName('hugosol/pi-babel')).toBe('pi-babel')
    expect(dockDisplayName('alpha')).toBe('alpha')
    expect(dockDisplayName('team/alpha//')).toBe('alpha')
    expect(dockDisplayName(' team/work\\alpha\\/ ')).toBe('alpha')
  })

  it('没有非空段时保留 ID', () => {
    expect(dockDisplayName('///')).toBe('///')
  })
})
