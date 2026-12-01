import { randomBytes } from 'node:crypto'
import { templateDbName } from './helpers/test-db'

if (!process.env.BAUHERR_TEST_TEMPLATE_DB) {
  const runTag = `${process.pid}_${randomBytes(2).toString('hex')}`
  process.env.BAUHERR_TEST_TEMPLATE_DB = templateDbName(runTag)
  process.env.VITEST_DB_SUFFIX ??= runTag
  const built = Bun.spawnSync(['bun', new URL('./build-template-db.ts', import.meta.url).pathname], {
    env: process.env,
    stdio: ['ignore', 'inherit', 'inherit'],
  })
  if (built.exitCode !== 0) throw new Error('template database build failed')
}
