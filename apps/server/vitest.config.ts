import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitest/config'

const bunServer = [
  'tests/health-route.test.ts',
  'tests/stale-jobs.test.ts',
  'tests/api-key.test.ts',
  'tests/account-lock.test.ts',
  'tests/hold-strip.test.ts',
  'tests/login-limits.test.ts',
]
const bunUi = [
  'tests/ui/forge-hold-banner.test.ts',
  'tests/ui/inbox-steer.test.ts',
  'tests/ui/inbox-decision-card.test.ts',
  'tests/ui/releases-page.test.ts',
]

export default defineConfig({
  oxc: { jsx: { runtime: 'automatic' } },
  resolve: {
    alias: {
      '@payload-config': fileURLToPath(new URL('./src/payload.config.ts', import.meta.url)),
      '@': fileURLToPath(new URL('./src/app/(app)', import.meta.url)),
    },
  },
  test: {
    globalSetup: ['tests/global-setup.ts'],
    projects: [
      {
        extends: true,
        test: { name: 'server', include: ['tests/**/*.test.ts'], exclude: ['tests/ui/**', ...bunServer] },
      },
      {
        extends: true,
        test: { name: 'ui', include: ['tests/ui/**/*.test.ts'], environment: 'jsdom', exclude: bunUi },
      },
    ],
    testTimeout: 60_000,
    hookTimeout: 120_000,
  },
})
