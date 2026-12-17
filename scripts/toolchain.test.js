import { expect, test } from 'bun:test'
import { checkToolchain } from './toolchain.mjs'

const policy = { node: { version: '20.10.0', minimum_version: '18.0.0' }, bun: { version: '1.2.3' } }
const base = { node: policy.node.version, bun: policy.bun.version }

for (const [name, lower, patch, minor, major] of [
  ['node', '20.9.9', '20.10.1', '20.11.0', '21.0.0'],
  ['bun', '1.2.2', '1.2.4', '1.10.0', '2.0.0'],
]) {
  const check = version => checkToolchain({ ...base, [name]: version }, policy)
  test(`${name}: reject older versions and prereleases of the baseline`, () => {
    for (const version of [lower, `${base[name]}-rc.1`]) {
      expect(() => check(version)).toThrow(`${name} ${version}`)
    }
  })
  test(`${name}: compatible upgrades keep the configured compilation target`, () => {
    for (const version of [base[name], patch, minor]) {
      const result = check(version)
      expect(result.nodeTarget).toBe('node20.10.0')
      expect(result.warnings).toEqual([])
    }
  })
  test(`${name}: warn but allow a higher major and report the actual version`, () => {
    const result = check(major)
    expect(result.warnings).toEqual([expect.stringContaining(`${name} ${major}`)])
    expect(result.versions[name]).toBe(major)
    expect(result.nodeTarget).toBe('node20.10.0')
  })
}
