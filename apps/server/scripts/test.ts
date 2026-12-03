import { randomBytes } from 'node:crypto'
import { buildTemplateDb, dropRunTestDbs, pruneStaleTestDbs, templateDbName } from '../tests/helpers/test-db'

const runs = [
  ['--path-ignore-patterns', 'tests/ui/**'],
  ['--preload', './tests/ui/happy-dom-preload.ts', 'tests/ui'],
]

const runTag = `${process.pid}_${randomBytes(2).toString('hex')}`
process.env.BAUHERR_TEST_TEMPLATE_DB = templateDbName(runTag)
process.env.BAUHERR_TEST_DB_SUFFIX ??= runTag
await pruneStaleTestDbs()
const dropTemplate = await buildTemplateDb()

const exitCodes: number[] = []
for (const run of runs) {
  const child = Bun.spawn(['bun', 'test', '--parallel', ...run, ...Bun.argv.slice(2)], {
    env: process.env,
    stdio: ['inherit', 'inherit', 'inherit'],
  })
  exitCodes.push(await child.exited)
}

await dropTemplate()
await dropRunTestDbs(runTag)
process.exit(exitCodes.every((code) => code === 0) ? 0 : 1)
