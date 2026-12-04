import type { Payload } from 'payload'
import { decide } from '../src/core/decide'
import type { Criterion } from '../src/core/record/schema'
import { coreDbOn } from '../tests/core/db'
import { engineOn } from '../tests/core/harness'
import { edit, mirrorSource, patch, toBrief, workOn } from '../tests/core/scenario'
import { readRecord } from '../src/core/record/store'

const o = { overrideAccess: true } as const

export const STAGE_TITLES = {
  building: 'Stage view of a build',
  stoppable: 'Stage view of a run to stop',
  briefWaits: 'Stage view of a Brief that waits',
  done: 'Stage view of a finished ticket',
} as const

const criterion = (n: number, text: string): Criterion => ({
  id: `c${n}`,
  text,
  verify: { kind: 'test', how: 'Run the test' },
  status: 'open',
  proof: [],
})

const brief = (goal: string) => ({
  goal,
  criteria: [criterion(1, 'The export streams in chunks.'), criterion(2, 'The page shows the progress.')],
  constraints: ['Keep node --test for packages/runner.'],
  plan: { steps: ['Measure the baseline.', 'Stream the export.', 'Show the progress.'] },
})

export const seedStages = async (p: Payload): Promise<void> => {
  const known = await p.find({ collection: 'workspaces', where: { slug: { equals: 'stages' } }, limit: 1, ...o })
  if (known.docs.length) return
  const named = { name: 'Stages', slug: 'stages' }
  const workspace = Number((await p.create({ collection: 'workspaces', data: named, ...o })).id)
  const data = { name: 'Stages App', slug: 'stages-app', workspace, state: 'active' }
  const product = Number((await p.create({ collection: 'products', data, ...o })).id)
  const ids = { workspace, otherWorkspace: workspace, product }
  const engine = engineOn(coreDbOn(p, ids, async () => {}), undefined, new Date())
  const mirror = await mirrorSource(engine)
  const titled: [number, string][] = []
  const building = await toBrief(engine, false)
  await edit(engine, building, 'brief', brief(STAGE_TITLES.building))
  titled.push([building, STAGE_TITLES.building])
  const stoppable = await toBrief(engine, false)
  await patch(engine, stoppable, 21)
  titled.push([stoppable, STAGE_TITLES.stoppable])
  titled.push([await toBrief(engine, true), STAGE_TITLES.briefWaits])
  const done = await toBrief(engine, false)
  await patch(engine, done, 22)
  await workOn(engine, done, 'verifier', { passed: true, patchId: 'p22', headSha: 'h22' })
  const card = { ask: 'result', choice: 'accept', seq: await engine.seq(done) }
  await decide(done, engine.owner, card, engine.deps())
  titled.push([done, STAGE_TITLES.done])
  for (const [id, title] of titled) {
    const { source } = (await readRecord(p, id)).record
    await mirror.item(source.number, { title })
  }
  for (const n of [21, 22]) await mirror.item(n, { kind: 'pr', head: `h${n}`, title: `Pull request ${n}` })
}
