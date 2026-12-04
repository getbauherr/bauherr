import { sql } from '@payloadcms/db-postgres'
import { afterAll, beforeAll, describe, expect, it } from 'bun:test'
import { decide, NotAllowedToDecide } from '../../src/core/decide'
import { postComment, requestConversation } from '../../src/core/requests/comments'
import { readEvents, readRecord } from '../../src/core/record/store'
import { NothingToStop, restartRun, stopRun } from '../../src/core/stop'
import { ticket } from '../../src/core/views/ticket'
import { openMcp, type Mcp } from './mcp-harness'

let m: Mcp
beforeAll(async () => {
  m = await openMcp('core_stop_run')
}, 120_000)
afterAll(async () => {
  await m?.e.drop()
})

const owner = () => ({ id: String(m.alpha.id), role: 'bauherr', workspaceIds: [m.e.db.workspace] })

const statuses = async (record: number) =>
  (
    await m.e.db.payload.db.drizzle.execute(
      sql`SELECT "status" FROM "stage_runs" WHERE "record_id" = ${record} ORDER BY "id"`,
    )
  ).rows.map((row) => row.status)

describe('stopping a run', () => {
  it('releases the run, keeps the stage and asks what to do, then retries on request', async () => {
    await m.e.drain()
    const record = await m.begin()
    await m.claimed(m.alpha)
    await stopRun(record, owner(), m.e.deps())
    expect(await statuses(record)).toEqual(['released'])
    const stored = await readRecord(m.e.db.payload, record)
    expect(stored.stage).toBe('intake')
    expect(stored.card).toMatchObject({ card: 'question', reason: 'stopped', options: ['retry', 'discard'] })
    await decide(record, owner(), { ask: 'question:stopped', choice: 'retry', seq: stored.card?.seq ?? 0 }, m.e.deps())
    expect(await statuses(record)).toEqual(['released', 'queued'])
    await m.e.drain()
  })

  it('restarts a run with one event and queues it again without asking anything', async () => {
    await m.e.drain()
    const record = await m.begin()
    await m.claimed(m.alpha)
    await restartRun(record, owner(), m.e.deps())
    expect(await statuses(record)).toEqual(['released', 'queued'])
    const types = (await readEvents(m.e.db.payload, record)).map((event) => event.type)
    expect(types.filter((type) => type === 'run.released')).toHaveLength(1)
    expect(types).not.toContain('question.asked')
    expect((await readRecord(m.e.db.payload, record)).card).toBeNull()
    await expect(restartRun(record, { ...owner(), role: 'product-owner' }, m.e.deps())).rejects.toThrow(
      NotAllowedToDecide,
    )
    await m.e.drain()
  })

  it('refuses a person who may not decide and a ticket without a live run', async () => {
    await m.e.drain()
    const record = await m.begin()
    await expect(stopRun(record, { ...owner(), role: 'product-owner' }, m.e.deps())).rejects.toThrow(
      NotAllowedToDecide,
    )
    await stopRun(record, owner(), m.e.deps())
    await expect(stopRun(record, owner(), m.e.deps())).rejects.toThrow(NothingToStop)
    await m.e.drain()
  })

  it('shows a steering comment as read once a heartbeat handed it over', async () => {
    await m.e.drain()
    const record = await m.begin()
    const run = await m.claimed(m.alpha)
    const { payload, workspace } = m.e.db
    await postComment(payload, {
      workspace,
      recordId: record,
      conversationId: await requestConversation(payload, workspace, record),
      text: 'keep node --test',
      fileIds: [],
      author: 'sam',
      role: 'bauherr',
      actorId: '1',
    })
    const before = await ticket(payload, { workspace, recordId: record })
    expect(before.steering).toMatchObject([{ text: 'keep node --test', readAt: null }])
    await m.call('heartbeat', { runId: run.runId, leaseToken: run.leaseToken }, m.agent(m.alpha))
    const after = await ticket(payload, { workspace, recordId: record })
    const delivered = (await readEvents(payload, record)).findLast((e) => e.type === 'run.comments.delivered')
    expect(after.steering[0]?.readAt).toBe(delivered?.createdAt ?? null)
    await m.e.drain()
  })
})
