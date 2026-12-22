import { defineConfig } from '@playwright/test'
import config from './playwright.config'

// 只有显式选择此配置才授权真实网卡；Playwright worker 与后端子进程继承。
process.env.PI_ARGONAUTS_MANUAL_NETWORK = '1'

export default defineConfig({
  ...config,
  workers: 1,
  testMatch: '**/lanAccess.manual.spec.ts',
  testIgnore: [],
})
