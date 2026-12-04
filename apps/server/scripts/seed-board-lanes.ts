import { sql } from '@payloadcms/db-postgres'
import type { Payload } from 'payload'
import { readRecord, setRank } from '../src/core/record/store'
import { claim } from '../src/core/run/leases'
import { coreDbOn } from '../tests/core/db'
import { engineOn, type Engine } from '../tests/core/harness'
import { mirrorSource, patch, toBrief, workOn } from '../tests/core/scenario'

const o = { overrideAccess: true } as const

export const LANE_TITLES = {
  briefWaits: 'Lane Brief waits',
  running: 'Lane run with a plan',
  silent: 'Lane run gone silent',
  back: 'Lane ticket sent back',
} as const

const PLAN = ['Measure the baseline.', 'Stream the export.', 'Show the progress.']

const claimed = async (engine: Engine, id: number, steps: object[]): Promise<void> => {
  const { payload, workspace } = engine.db
  await setRank(payload, id, -1000)
  await claim(payload, { workspace, role: 'builder', by: 'seed-lane', now: engine.clock.now })
  await setRank(payload, id, 0)
  const json = JSON.stringify(steps)
  await payload.db.drizzle.execute(
    sql`UPDATE "stage_runs" SET "steps" = ${json}::jsonb WHERE "record_id" = ${id} AND "status" = 'claimed'`,
  )
}

const withPlan = (engine: Engine, id: number) => {
  const steps = JSON.stringify(PLAN)
  return engine.db.payload.db.drizzle.execute(
    sql`UPDATE "records" SET "data" = jsonb_set("data", '{plan,steps}', ${steps}::jsonb) WHERE "id" = ${id}`,
  )
}

export const seedBoardLanes = async (p: Payload): Promise<void> => {
  const known = await p.find({ collection: 'workspaces', where: { slug: { equals: 'lanes' } }, limit: 1, ...o })
  if (known.docs.length) return
  const named = { name: 'Lanes', slug: 'lanes' }
  const workspace = Number((await p.create({ collection: 'workspaces', data: named, ...o })).id)
  const data = { name: 'Lanes App', slug: 'lanes-app', workspace, state: 'active' }
  const product = Number((await p.create({ collection: 'products', data, ...o })).id)
  const ids = { workspace, otherWorkspace: workspace, product }
  const engine = engineOn(coreDbOn(p, ids, async () => {}), undefined, new Date())
  const mirror = await mirrorSource(engine)
  const step = (planStep: number) => ({ at: new Date().toISOString(), text: `Working on step ${planStep}`, planStep })
  const titled: [number, string][] = [[await toBrief(engine, true), LANE_TITLES.briefWaits]]
  const running = await toBrief(engine, false)
  await withPlan(engine, running)
  await claimed(engine, running, [step(1), step(2)])
  titled.push([running, LANE_TITLES.running])
  const silent = await toBrief(engine, false)
  await claimed(engine, silent, [step(1)])
  await p.db.drizzle.execute(
    sql`UPDATE "stage_runs" SET "updated_at" = now() - interval '12 minutes' WHERE "record_id" = ${silent}`,
  )
  titled.push([silent, LANE_TITLES.silent])
  const back = await toBrief(engine, false)
  await patch(engine, back, 31)
  await workOn(engine, back, 'verifier', { passed: false, patchId: 'p31', headSha: 'h31' })
  titled.push([back, LANE_TITLES.back])
  for (const [id, title] of titled) {
    const { source } = (await readRecord(p, id)).record
    await mirror.item(source.number, { title })
  }
}
