import { randomBytes } from 'node:crypto'
import { setDefaultTimeout } from 'bun:test'
import { templateDbName } from './helpers/test-db'

process.env.PAYLOAD_SECRET ??= 'test-secret'
process.env.ENCRYPTION_KEY ??= 'test-key'

if (!process.env.BAUHERR_TEST_TEMPLATE_DB) {
  const runTag = `${process.pid}_${randomBytes(2).toString('hex')}`
  process.env.BAUHERR_TEST_TEMPLATE_DB = templateDbName(runTag)
  process.env.BAUHERR_TEST_DB_SUFFIX ??= runTag
  const built = Bun.spawnSync(['bun', new URL('./build-template-db.ts', import.meta.url).pathname], {
    env: process.env,
    stdio: ['ignore', 'inherit', 'inherit'],
  })
  if (built.exitCode !== 0) throw new Error('template database build failed')
}

setDefaultTimeout(120_000)
