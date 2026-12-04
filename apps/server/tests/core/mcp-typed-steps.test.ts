import { sql } from '@payloadcms/db-postgres'
import { afterAll, beforeAll, describe, expect, it } from 'bun:test'
import { z } from 'zod'
import { openMcp, type Mcp } from './mcp-harness'

let m: Mcp
beforeAll(async () => {
  m = await openMcp('core_mcp_typed_steps')
}, 120_000)
afterAll(async () => {
  await m?.e.drop()
})

const rows = async (query: ReturnType<typeof sql>) => (await m.e.db.payload.db.drizzle.execute(query)).rows

describe('typed heartbeat', () => {
  it('stores typed steps and criteria self-checks apart from the verdict, and the model of the session', async () => {
    await m.e.drain()
    await m.begin()
    const { session } = z
      .object({ session: z.string() })
      .parse(
        await m.call(
          'connect',
          { role: 'builder', clientSession: 'test-session-1', model: 'claude-sonnet-5' },
          m.agent(m.alpha),
        ),
      )
    const work = z
      .object({ runId: z.number(), leaseToken: z.string() })
      .parse(await m.call('next_work', { session }, m.agent(m.alpha)))
    const ids = { runId: work.runId, leaseToken: work.leaseToken }
    const step = { text: 'bun test', kind: 'command', planStep: 2, output: 'ok', files: ['a.ts'] }
    await m.call('heartbeat', { ...ids, step, criteria: [{ id: 'c1', status: 'met' }] }, m.agent(m.alpha))
    await m.call('heartbeat', { ...ids, criteria: [{ id: 'c2', status: 'open' }] }, m.agent(m.alpha))
    await m.call('heartbeat', { ...ids, step: 'plain' }, m.agent(m.alpha))
    const [row] = await rows(
      sql`SELECT "steps", "criteria_checks", "model" FROM "stage_runs" WHERE "id" = ${work.runId}`,
    )
    const typed = { kind: 'command', planStep: 2, output: 'ok', files: ['a.ts'] }
    expect(row?.steps).toMatchObject([typed, { text: 'plain' }])
    expect(row?.criteria_checks).toEqual({ c1: 'met', c2: 'open' })
    expect(row?.model).toBe('claude-sonnet-5')
    await m.e.drain()
  })
})
