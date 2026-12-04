import { sql } from '@payloadcms/db-postgres'
import { afterEach, describe, expect, it } from 'bun:test'
import { archive, discard } from '../../src/core/archive'
import { decide, InvalidDecision } from '../../src/core/decide'
import { answerDecision, pinFrom, retryFrom } from '../../src/core/refine/answer'
import { addMockupVersion, latestHtmlMockup } from '../../src/core/refine/mockup'
import { mirrorRefined } from '../../src/core/refine/mirror'
import { messageOf } from '../../src/core/refine/context'
import { ModelNotConnected } from '../../src/core/retro/model'
import { refineTurn, type RefineDeps } from '../../src/core/refine/turn'
import { refinementOf } from '../../src/core/refine/view'
import { readEvents, readRecord } from '../../src/core/record/store'
import { BRIEF, flowHarness } from './modules-harness'

const f = flowHarness('core_refine_flow')

afterEach(() => f.h.rows(sql`DELETE FROM "attachments"`))

const ACCEPTED = { outcome: 'accepted', type: 'bug', reason: 'clear' }
const ONE_WAY = { door: 'one-way', areas: [], rollback: 'restore a backup' }
const OPTIONS = [
  { id: 'a', label: 'Disk', preview: 'Write it to local disk.' },
  { id: 'b', label: 'Bucket', preview: 'Stream it to a bucket.' },
]
const PAGE = '<!doctype html><html><body><p>Export</p></body></html>'

const owner = () => ({ id: 'u7', role: 'bauherr', workspaceIds: [f.h.ids.workspace], name: 'sam@example.com' })

const briefCard = async () => {
  const s = await f.start('active')
  await f.work(s.id, 'builder', ACCEPTED)
  const decisions = [{ question: 'Stream the file?', recommended: 'a', options: OPTIONS }]
  await f.work(s.id, 'builder', { ...BRIEF, risk: ONE_WAY, decisions })
  return s
}

const reply = (body: object): RefineDeps => ({
  model: () => Promise.resolve(JSON.stringify({ reply: 'Noted.', topics: [], ...body })),
  writesMockups: () => Promise.resolve(true),
})

const answerD1 = (id: number) =>
  answerDecision(f.h.payload(), owner(), { recordId: id, decisionId: 'd1', option: 'b' }, f.clock.now)

const refine = async (id: number, deps: RefineDeps) =>
  refineTurn(f.h.payload(), deps, { workspace: f.h.ids.workspace, recordId: id, from: await answerD1(id) })

const ASK = {
  status: 'ask',
  next: {
    ref: 'risk',
    why: 'Risk is a one-way door.',
    question: 'Ship to everyone?',
    options: [{ label: 'Yes' }, { label: 'Behind a setting', detail: 'An extra switch.' }],
    recommended: 2,
  },
}

const events = async (id: number) => (await readEvents(f.h.payload(), id)).map((event) => event.type)

describe('a refinement turn after an answer', () => {
  it('stores the answer, applies the patch to the record and asks the next question', async () => {
    const s = await briefCard()
    const patch = {
      criteria: { change: [{ id: 'c1', text: 'The list shows all its rows' }], remove: ['c3'] },
      plan: { add: ['Show the progress'] },
    }
    const out = await refine(s.id, reply({ ...ASK, patch, refs: ['c1'] }))
    expect(out).toMatchObject({ kind: 'refined', status: 'ask' })
    const { record } = await readRecord(f.h.payload(), s.id)
    expect(record.criteria.map((c) => c.id)).toEqual(['c1', 'c2'])
    expect(record.criteria[0]?.text).toBe('The list shows all its rows')
    expect(record.plan.steps).toEqual(['fix the query', 'Show the progress'])
    expect(record.decisions[0]).toMatchObject({ id: 'd1', answer: 'b', by: 'owner' })
    const asked = { id: 'd2', part: 'risk', recommended: 'b', why: 'Risk is a one-way door.' }
    expect(record.decisions[1]).toMatchObject(asked)
    const view = refinementOf(await readEvents(f.h.payload(), s.id))
    expect(view.turns).toHaveLength(1)
    expect(view.turns[0]).toMatchObject({ owner: { text: 'Bucket' }, reply: 'Noted.', status: 'ask' })
    expect(view.changes).toEqual(['Changed: C1', 'Removed: C3', 'Added: Plan step 2'])
  })

  it('says nothing is open when the model finds nothing more, and then asks nothing', async () => {
    const s = await briefCard()
    await refine(s.id, reply({ status: 'done' }))
    const { record } = await readRecord(f.h.payload(), s.id)
    expect(record.decisions).toHaveLength(1)
    expect(refinementOf(await readEvents(f.h.payload(), s.id)).topics).toEqual([])
  })

  it('does not add a question while one of the Brief is still open', async () => {
    const s = await f.start('active')
    await f.work(s.id, 'builder', ACCEPTED)
    const two = [
      { question: 'First?', recommended: 'a', options: OPTIONS },
      { question: 'Second?', recommended: 'a', options: OPTIONS },
    ]
    await f.work(s.id, 'builder', { ...BRIEF, risk: ONE_WAY, decisions: two })
    await refine(s.id, reply(ASK))
    expect((await readRecord(f.h.payload(), s.id)).record.decisions).toHaveLength(2)
  })

  it('keeps the answer when the model fails and runs again on Retry', async () => {
    const s = await briefCard()
    const broken: RefineDeps = {
      model: () => Promise.reject(new Error('gateway down')),
      writesMockups: async () => true,
    }
    expect(await refine(s.id, broken)).toEqual({ kind: 'failed', reason: 'gateway down' })
    const { record } = await readRecord(f.h.payload(), s.id)
    expect(record.decisions[0]?.answer).toBe('b')
    expect(await events(s.id)).toContain('brief.refine-failed')
    const [failed] = refinementOf(await readEvents(f.h.payload(), s.id)).failed
    const from = await retryFrom(f.h.payload(), owner(), s.id, failed?.id ?? 0)
    const input = { workspace: f.h.ids.workspace, recordId: s.id, from }
    const out = await refineTurn(f.h.payload(), reply({ status: 'done' }), input)
    expect(out).toMatchObject({ kind: 'refined', status: 'done' })
    expect(refinementOf(await readEvents(f.h.payload(), s.id)).failed).toEqual([])
  })

  it('marks a turn as unreachable when no model is connected, and not otherwise', async () => {
    const s = await briefCard()
    const down: RefineDeps = {
      model: () => Promise.reject(new ModelNotConnected('The model gateway is not set up.')),
      writesMockups: async () => true,
    }
    await refine(s.id, down)
    const [failed] = refinementOf(await readEvents(f.h.payload(), s.id)).failed
    expect(failed).toMatchObject({ unreachable: true })
    const plain = await briefCard()
    await refine(plain.id, { model: () => Promise.reject(new Error('timeout')), writesMockups: async () => true })
    expect(refinementOf(await readEvents(f.h.payload(), plain.id)).failed[0]).toMatchObject({ unreachable: false })
  })

  it('hands an own answer that is a question to the model and stores its reply', async () => {
    const s = await briefCard()
    const asked = 'What is the executor step?'
    const seen: string[] = []
    const deps: RefineDeps = {
      model: (_workspace, _system, turns) => {
        seen.push(turns[0]?.content ?? '')
        const body = { reply: 'It is the stage where a session builds the change.', status: 'done', topics: [] }
        return Promise.resolve(JSON.stringify(body))
      },
      writesMockups: async () => true,
    }
    const from = await answerDecision(
      f.h.payload(),
      owner(),
      { recordId: s.id, decisionId: 'd1', own: asked },
      f.clock.now,
    )
    expect(messageOf(from)).toBe(`My question, not an answer, at question d1: ${asked}`)
    await refineTurn(f.h.payload(), deps, { workspace: f.h.ids.workspace, recordId: s.id, from })
    expect(seen[0]).toContain(asked)
    const [turn] = refinementOf(await readEvents(f.h.payload(), s.id)).turns
    expect(turn).toMatchObject({ owner: { text: asked }, reply: 'It is the stage where a session builds the change.' })
  })

  it('treats a patch that names a missing criterion as a failed turn and changes nothing', async () => {
    const s = await briefCard()
    const out = await refine(s.id, reply({ status: 'done', patch: { criteria: { remove: ['c9'] } } }))
    expect(out).toMatchObject({ kind: 'failed' })
    expect((await readRecord(f.h.payload(), s.id)).record.criteria).toHaveLength(3)
  })

  it('treats an answer that is not JSON as a failed turn', async () => {
    const s = await briefCard()
    const text: RefineDeps = { model: async () => 'I think so.', writesMockups: async () => true }
    expect(await refine(s.id, text)).toMatchObject({ kind: 'failed' })
  })

  it('refuses an answer to a question that is not open', async () => {
    const s = await briefCard()
    await answerD1(s.id)
    await expect(answerD1(s.id)).rejects.toBeInstanceOf(InvalidDecision)
  })
})

describe('approving after a refinement', () => {
  it('approves the refined Brief and the ticket moves on to Build', async () => {
    const s = await briefCard()
    await refine(s.id, reply({ status: 'done', patch: { goal: 'A sharper goal.' } }))
    const seq = (await f.view(s.id)).card?.seq ?? -1
    await decide(s.id, owner(), { ask: 'brief', choice: 'approve', seq }, f.subDeps())
    expect(await f.view(s.id)).toMatchObject({ stage: 'build' })
    expect((await readRecord(f.h.payload(), s.id)).record.goal).toBe('A sharper goal.')
  })
})

describe('the forge mirror of a Brief that came back', () => {
  it('shows the refined goal in the status comment', async () => {
    const s = await f.start('active')
    await f.work(s.id, 'builder', ACCEPTED)
    await f.work(s.id, 'builder', BRIEF)
    const back = { ask: 'working', choice: 'back-to-brief', seq: 0, note: 'Redo it' }
    await decide(s.id, owner(), back, f.subDeps())
    const decisions = [{ question: 'Stream the file?', recommended: 'a', options: OPTIONS }]
    await f.work(s.id, 'builder', { ...BRIEF, risk: ONE_WAY, decisions })
    await refine(s.id, reply({ status: 'done', patch: { goal: 'A sharper goal.' } }))
    await mirrorRefined(f.subDeps(), s.id)
    const bodies = (await f.comments(s.repo)).map((comment) => comment.body)
    expect(bodies.some((body) => body.includes('A sharper goal.'))).toBe(true)
  })

  it('writes nothing to the forge while the first Brief is still being refined', async () => {
    const s = await briefCard()
    await refine(s.id, reply({ status: 'done', patch: { goal: 'A sharper goal.' } }))
    await mirrorRefined(f.subDeps(), s.id)
    const bodies = (await f.comments(s.repo)).map((comment) => comment.body)
    expect(bodies.some((body) => body.includes('A sharper goal.'))).toBe(false)
  })
})

describe('a comment on a mockup pin', () => {
  const withMockup = async () => {
    const s = await briefCard()
    const runs = await f.h.rows(
      sql`SELECT "id" FROM "stage_runs" WHERE "record_id" = ${s.id} AND "stage" = 'brief'`,
    )
    const run = runs[0]
    const first = { workspace: f.h.ids.workspace, runId: Number(run?.id), caption: 'Export page', html: PAGE, id: 0 }
    await f.h.payload().db.drizzle.execute(sql`
      INSERT INTO "attachments" ("workspace_id", "record_id", "run_id", "stage", "kind", "caption", "content_type",
        "byte_size", "content", "token_hash", "lease_hash", "expires_at", "updated_at", "created_at")
      VALUES (${first.workspace}, ${s.id}, ${first.runId}, 'brief', 'mockup', ${first.caption}, 'text/html', 10,
        ${Buffer.from(PAGE).toString('base64')}, ${`seed-${s.id}`}, 'seed', now(), now(), now())`)
    const latest = await latestHtmlMockup(f.h.payload(), s.id)
    return { s, latest: latest! }
  }

  it('numbers the pin, adds a new version of the mockup and marks it changed', async () => {
    const { s, latest } = await withMockup()
    const pin = { recordId: s.id, attachment: latest.id, x: 40, y: 60, text: 'Which address?' }
    const from = await pinFrom(f.h.payload(), owner(), pin)
    expect(from.pin?.n).toBe(1)
    const patch = { mockup: PAGE.replace('Export', 'Export, mails to you@example.com') }
    const out = await refineTurn(f.h.payload(), reply({ status: 'done', patch }), {
      workspace: f.h.ids.workspace,
      recordId: s.id,
      from,
    })
    expect(out).toMatchObject({ kind: 'refined' })
    const next = await latestHtmlMockup(f.h.payload(), s.id)
    expect(next?.id).toBeGreaterThan(latest.id)
    expect(next?.html).toContain('you@example.com')
    const view = refinementOf(await readEvents(f.h.payload(), s.id))
    expect(view.pins).toEqual([{ n: 1, attachment: latest.id, x: 40, y: 60, text: 'Which address?' }])
    expect(view.turns[0]?.refs[0]).toBe('pin1')
    expect(view.changes).toEqual(['Changed: Mockup'])
  })

  it('ignores new HTML when the connection does not write mockups', async () => {
    const { s, latest } = await withMockup()
    const pin = { recordId: s.id, attachment: latest.id, x: 1, y: 2, text: 'Bigger?' }
    const from = await pinFrom(f.h.payload(), owner(), pin)
    const deps = { ...reply({ status: 'done', patch: { mockup: PAGE } }), writesMockups: async () => false }
    await refineTurn(f.h.payload(), deps, { workspace: f.h.ids.workspace, recordId: s.id, from })
    expect((await latestHtmlMockup(f.h.payload(), s.id))?.id).toBe(latest.id)
  })

  it('refuses a comment on a version that is no longer the latest', async () => {
    const { s, latest } = await withMockup()
    await addMockupVersion(f.h.payload(), s.id, latest, PAGE.replace('Export', 'Export 2'))
    const input = { recordId: s.id, attachment: latest.id, x: 1, y: 2, text: 'Old' }
    await expect(pinFrom(f.h.payload(), owner(), input)).rejects.toBeInstanceOf(InvalidDecision)
  })
})

describe('dropping a ticket at any time', () => {
  it('discards a Brief with open questions, closes the issue as not planned and stores the reason', async () => {
    const s = await briefCard()
    expect((await f.view(s.id)).card?.card).toBe('brief')
    await discard(s.id, owner(), f.subDeps(), 'Not for us')
    expect(await f.view(s.id)).toMatchObject({ waitingOn: 'nobody', card: null })
    const closed = (await readEvents(f.h.payload(), s.id)).find((event) => event.type === 'ticket.closed')
    expect(closed?.data).toEqual({ reason: 'discarded', note: 'Not for us' })
    const comments = await f.comments(s.repo)
    expect(comments.some((c) => c.body.includes('Discarded by sam@example.com: Not for us'))).toBe(true)
    expect(await f.fake().tickets(s.repo).get('1')).toMatchObject({ state: 'closed', closeReason: 'not_planned' })
  })

  it('archives with a reason and cannot be dropped twice', async () => {
    const s = await briefCard()
    await archive(s.id, owner(), f.subDeps(), 'Later')
    const closed = (await readEvents(f.h.payload(), s.id)).find((event) => event.type === 'ticket.closed')
    expect(closed?.data).toEqual({ reason: 'archived', note: 'Later' })
    await expect(discard(s.id, owner(), f.subDeps())).rejects.toBeInstanceOf(InvalidDecision)
  })
})
