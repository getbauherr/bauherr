import { sql } from '@payloadcms/db-postgres'
import { afterAll, beforeAll, describe, expect, it } from 'bun:test'
import { noSessionSentence } from '../../src/app/(app)/lib/no-session'
import { rowOf } from '../../src/app/(app)/lib/inbox-entries'
import { threadOf } from '../../src/app/(app)/lib/inbox-thread'
import { board } from '../../src/core/views/board'
import { noAgentConnected } from '../../src/core/views/holds'
import { loadInbox } from '../../src/core/views/inbox'
import { waitingOnOwner } from '../../src/core/views/owner'
import { ticket } from '../../src/core/views/ticket'
import { refsOf } from '../helpers/ticket-source'
import { connectSessions } from './scenario'
import { openViews, seed, type Seeded } from './views-harness'

let s: Seeded
const filter = () => ({ workspace: s.e.db.workspace, now: new Date() })
const first = { you: 100, working: 100, others: 100, done: 100 }

beforeAll(async () => {
  s = await seed(await openViews('core_views_no_session'))
}, 240_000)
afterAll(async () => {
  await s?.e.drop()
})

const cardOf = async () =>
  Object.values((await board(s.e.db.payload, filter())).stages)
    .flat()
    .find((c) => c.recordId === s.names.reviewing)

describe('a queued run while no session of its role is connected', () => {
  it('shows on the board as waiting for a session and counts as waiting on the owner', async () => {
    const card = await cardOf()
    expect(card).toMatchObject({ status: 'waiting-for-session', state: 'owner' })
    expect(card?.noSession?.role).toBe('reviewer')
    expect(await waitingOnOwner(s.e.db.payload, s.e.db.workspace)).toBeGreaterThan(0)
  })

  it('is the hold the bar above the app names, per role', async () => {
    const holds = await noAgentConnected(s.e.db.payload, filter())
    expect(holds.map((hold) => hold.role)).toEqual(['builder', 'reviewer', 'verifier'])
    expect(holds.every((hold) => hold.queued > 0)).toBe(true)
  })

  it('is listed in the Inbox with the sentence that says what to do', async () => {
    const { you, working } = await loadInbox(s.e.db.payload, filter(), first)
    const card = you.cards.find((c) => c.recordId === s.names.reviewing)
    expect(card).toBeDefined()
    expect(working.cards.some((c) => c.recordId === s.names.reviewing)).toBe(false)
    const row = rowOf(card as NonNullable<typeof card>)
    expect(row.waits).toBe('Session')
    expect(you.cards.at(-1)?.noSession).not.toBeNull()
    const waiting = you.cards.findIndex((c) => c.noSession !== null)
    expect(you.cards.slice(waiting).every((c) => c.noSession !== null)).toBe(true)
    expect(row.sentence).toMatch(/^No reviewer session is connected, so the review of #\d+ has not started/)
  })

  it('tells the owner on the ticket page and in the chat', async () => {
    const view = await ticket(s.e.db.payload, { workspace: s.e.db.workspace, recordId: s.names.reviewing })
    expect(view).toMatchObject({ status: 'waiting-for-session', noSession: { role: 'reviewer' } })
    const thread = threadOf({ ...view, decision: null }, refsOf(), [], 'result')
    const text = JSON.stringify(thread.messages[0])
    expect(text).toContain('No reviewer session is connected')
    expect(text).not.toContain('Nothing needs you')
  })

  it('goes back to queued once a session of the role is connected, and stays queued for a Runner Product', async () => {
    await connectSessions(s.e)
    await s.e.db.payload.db.drizzle.execute(sql`UPDATE "stage_runs" SET "leased_by" = NULL, "status" = 'queued'
      WHERE "record_id" = ${s.names.reviewing} AND "role" = 'reviewer'`)
    expect(await cardOf()).toMatchObject({ status: 'queued', state: 'agents', noSession: null })
    const { you } = await loadInbox(s.e.db.payload, filter(), first)
    expect(you.cards.some((c) => c.recordId === s.names.reviewing)).toBe(false)
    await s.e.db.payload.db.drizzle.execute(sql`UPDATE "agent_sessions" SET "disconnected_at" = now()`)
    expect(await cardOf()).toMatchObject({ status: 'waiting-for-session' })
    await s.e.db.payload.db.drizzle.execute(sql`UPDATE "products" SET "executor" = 'runner'`)
    expect(await cardOf()).toMatchObject({ status: 'queued', noSession: null })
  })
})

describe('the sentence', () => {
  const now = Date.now()
  const since = new Date(now - 5 * 3_600_000).toISOString()

  it('names the role, the work and how long it has waited', () => {
    expect(noSessionSentence(1011, { role: 'reviewer', since }, now)).toBe(
      'No reviewer session is connected, so the review of #1011 has not started (queued 5 h).',
    )
    expect(noSessionSentence(7, { role: 'builder', since }, now)).toContain('the build of #7')
    expect(noSessionSentence(7, { role: 'verifier', since }, now)).toContain('the check of #7')
  })
})
