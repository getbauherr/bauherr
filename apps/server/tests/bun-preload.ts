import { createHash } from 'node:crypto'
import { setDefaultTimeout } from 'bun:test'
import { ensureTemplateDb, templateDbName } from './helpers/test-db'

if (!process.env.BUN_TEST_WORKER_ID) {
  throw new Error(
    'Run the server tests with `bun test --parallel` (or `bun run --filter server test`): ' +
      'without it a mock.module() leaks into the next test file.',
  )
}

process.env.PAYLOAD_SECRET ??= 'test-secret'
process.env.ENCRYPTION_KEY ??= 'test-key'

setDefaultTimeout(120_000)

const runTag = `${process.ppid}_${createHash('sha1').update(String(process.ppid)).digest('hex').slice(0, 4)}`
process.env.BAUHERR_TEST_DB_SUFFIX ??= runTag
process.env.BAUHERR_TEST_TEMPLATE_DB ??= templateDbName(runTag)

if (!process.argv[1]?.includes('/tests/ui/')) {
  await ensureTemplateDb().catch((e: NodeJS.ErrnoException) => {
    if (e.code !== 'ECONNREFUSED') throw e
  })
}
