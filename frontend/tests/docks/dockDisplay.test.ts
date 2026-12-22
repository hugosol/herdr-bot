// @vitest-environment node
import { describe, expect, it } from 'vitest'

import { dockDisplayName } from '../../src/docks/dockDisplay'

describe('dockDisplayName', () => {
  it('只保留 Windows 与 POSIX 路径的末级目录名', () => {
    expect(dockDisplayName('C:\\work\\alpha')).toBe('alpha')
    expect(dockDisplayName('D:\\projects\\alpha\\')).toBe('alpha')
    expect(dockDisplayName('/home/user/project')).toBe('project')
    expect(dockDisplayName('\\\\server\\share\\project')).toBe('project')
  })

  it('根目录没有普通末级名称时保留输入，不显示空白', () => {
    expect(dockDisplayName('/')).toBe('/')
    expect(dockDisplayName('C:\\')).toBe('C:')
    expect(dockDisplayName('')).toBe('')
  })
})
