import { buildTemplateDb, pruneStaleTestDbs } from './helpers/test-db'

await pruneStaleTestDbs()
await buildTemplateDb()
process.exit(0)
