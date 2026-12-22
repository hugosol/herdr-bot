import config from '../pi-argonauts.toml'

export function checkToolchain(actual, toolchain = config.toolchain) {
  const warnings = []
  for (const name of ['node', 'bun']) {
    const baseline = toolchain[name].version
    if (typeof baseline !== 'string' || !/^\d+\.\d+\.\d+$/.test(baseline)) {
      throw new Error(`pi-argonauts.toml: toolchain.${name}.version 必须为 x.y.z`)
    }
    const version = actual[name]
    if (Bun.semver.order(version, baseline) < 0) {
      throw new Error(`${name} ${version} 低于构建和测试基准 ${baseline}`)
    }
    if (version.split('.')[0] !== baseline.split('.')[0]) {
      warnings.push(`${name} ${version} 高于基准 ${baseline} 的主版本，继续执行`)
    }
  }
  return { nodeTarget: `node${toolchain.node.version}`, versions: actual, warnings }
}

if (import.meta.main) {
  const actual = { node: process.argv[2], bun: Bun.version }
  console.error(`[toolchain] Node.js ${actual.node}, Bun ${actual.bun}`)
  try {
    const result = checkToolchain(actual)
    for (const message of result.warnings) console.warn(`[toolchain] 警告：${message}`)
    console.log(JSON.stringify(result))
  } catch (error) {
    console.error(error instanceof Error ? error.message : error)
    process.exitCode = 1
  }
}
