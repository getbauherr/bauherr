import { FakeBackend, GithubError } from '@bauherr/adapters'
import { sql } from '@payloadcms/db-postgres'
import { beforeEach, describe, expect, it, spyOn } from 'bun:test'
import { advance } from '../../src/core/engine'
import { createWriter } from '../../src/core/forge/writer'
import { CAPS } from '../../src/core/caps'
import type { NewEvent } from '../../src/core/record/store'
import { appendEvent, createRecord, readEvents, readRecord } from '../../src/core/record/store'
import { mergeVia } from '../../src/jobs/engine-deps'
import { mirrorHarness, readerOf } from './mirror-harness'

const h = mirrorHarness('core_merge_refusals')

const setup = async () => {
  const repo = h.fresh()
  const fake = new FakeBackend({ native: true, user: 'jo' })
  const issue = await fake.tickets(repo).create({ title: 'broken', labels: ['bug'] })
  await fake.forge.createBranch(repo, 'fix')
  const headSha = fake.commit(repo, 'fix', 'a.txt', 'x')
  const pull = await fake.forge.openPullRequest(repo, { title: 'p', head: 'fix', base: 'main' })
  await h.sync({ [repo]: readerOf(fake) })
  const record = await createRecord(h.payload(), {
    workspace: h.ids.workspace,
    product: h.ids.product,
    source: { forge: 'github', repo, number: issue.number, reporter: 'jo', external: false, backlog: false },
    type: 'bug',
  })
  const writer = createWriter(h.payload(), { backend: async () => fake, now: () => new Date('2026-11-19T12:00:00Z') })
  const deps = {
    payload: h.payload(),
    configFor: async () => ({
      caps: { ...CAPS },
      riskAreas: [],
      deployChecks: false,
      deployNames: [],
      deployWaitMinutes: 60,
      requiredChecks: false,
      autoClose: true,
    }),
    now: new Date('2026-11-19T12:00:00Z'),
    merge: mergeVia(h.payload(), writer),
    forge: writer,
  }
  const append = (event: NewEvent) => appendEvent(h.payload(), record.id, event)
  const verified = async (pr: number, verifiedHead: string) => {
    const by = { actor: 'factory' } as const
    await append({ type: 'intake.accepted', data: {}, ...by })
    await append({ type: 'brief.submitted', data: { runId: '1' }, ...by })
    await append({ type: 'brief.approved', data: { by: 'rule' }, ...by })
    await append({ type: 'build.submitted', data: { runId: '2', patchId: 'p1', headSha, pr }, ...by })
    await append({ type: 'checks.finished', data: { patchId: 'p1', passed: true }, ...by })
    await append({ type: 'verify.passed', data: { runId: '3', patchId: 'p1', headSha: verifiedHead }, ...by })
  }
  return { repo, fake, record, headSha, pull, deps, verified }
}


const refuse = (s: Awaited<ReturnType<typeof setup>>, status: number, message: string) =>
  spyOn(s.fake.forge, 'mergePullRequest').mockRejectedValueOnce(
    new GithubError(status, 'PUT', `/repos/${s.repo}/pulls/${s.pull.number}/merge`, JSON.stringify({ message })),
  )
const typesOf = async (id: number) => (await readEvents(h.payload(), id)).map((e) => e.type)

beforeEach(async () => {
  await h.rows(sql`DELETE FROM "events"`)
  await h.rows(sql`DELETE FROM "records"`)
  await h.rows(sql`UPDATE "products" SET "state" = 'active' WHERE "id" = ${h.ids.product}`)
})

describe('a merge the forge refuses', () => {
  it('merges a draft pull request after marking it ready', async () => {
    const s = await setup()
    s.pull.draft = true
    await s.verified(s.pull.number, s.headSha)
    await advance(s.record.id, s.deps)
    const types = await typesOf(s.record.id)
    expect(types).toContain('ship.merged')
    expect(types).not.toContain('run.failed')
  })

  it('brings a branch that is behind up to date and verifies again, without a question', async () => {
    const s = await setup()
    await s.verified(s.pull.number, s.headSha)
    s.fake.commit(s.repo, 'main', 'b.txt', 'y')
    refuse(s, 405, 'Head branch is out of date. Review and try the merge again.')
    await advance(s.record.id, s.deps)
    const types = await typesOf(s.record.id)
    expect(types).toContain('pull.updated')
    expect(types).not.toContain('run.failed')
    expect(types).not.toContain('question.asked')
  })

  it('sends a merge conflict back to Build', async () => {
    const s = await setup()
    await s.verified(s.pull.number, s.headSha)
    s.fake.commit(s.repo, 'main', 'a.txt', 'other')
    refuse(s, 405, 'Pull Request is not mergeable')
    await advance(s.record.id, { ...s.deps, mayStart: async () => ({ ok: false, reason: 'test' }) })
    const types = await typesOf(s.record.id)
    expect(types).toContain('pull.conflicted')
    expect(types).not.toContain('question.asked')
    expect((await readRecord(h.payload(), s.record.id)).stage).toBe('build')
  })

  it('follows a head that moved under the merge', async () => {
    const s = await setup()
    await s.verified(s.pull.number, s.headSha)
    s.fake.commit(s.repo, 'fix', 'c.txt', 'z')
    await advance(s.record.id, s.deps)
    const types = await typesOf(s.record.id)
    expect(types).toContain('pull.updated')
    expect(types).not.toContain('question.asked')
    expect(types).not.toContain('run.failed')
  })

  it('asks once about a refusal it cannot fix, then merges on "Check again"', async () => {
    const s = await setup()
    await s.verified(s.pull.number, s.headSha)
    const merge = refuse(s, 405, 'At least 1 approving review is required by reviewers with write access.')
    await advance(s.record.id, s.deps)
    const stored = await readRecord(h.payload(), s.record.id)
    expect(stored.card).toMatchObject({ reason: 'failed-runs', options: ['check-again', 'discard'] })
    expect(merge).toHaveBeenCalledTimes(1)
    await appendEvent(h.payload(), s.record.id, {
      type: 'question.answered',
      data: { option: 'check-again' },
      actor: 'owner',
    })
    await advance(s.record.id, s.deps)
    expect(merge).toHaveBeenCalledTimes(2)
    expect(await typesOf(s.record.id)).toContain('ship.merged')
  })
})
