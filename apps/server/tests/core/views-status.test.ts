import { describe, expect, it } from 'bun:test'
import { parseEvent } from '../../src/core/events'
import { labelOf } from '../../src/core/views/labels'
import { isStuck, statusOf, stateOf, STUCK_REASONS, type StatusInput } from '../../src/core/views/status'
import { STATUS_WORDS } from '../../src/app/(app)/lib/status-words'
import { SAMPLES } from './fixtures'

const card = (kind: 'brief' | 'result' | 'question', reason: string) => ({ card: kind, reason, options: [], seq: 1 })

const base: StatusInput = {
  stage: 'build', waitingOn: 'agents', card: null, parked: null, hasRun: true, reviewer: false, claimed: true,
  noSession: false, questionDrafted: false, ended: null,
}

describe('stuck', () => {
  it('is a question card with reason failed-runs, verify-rounds or reporter-silent', () => {
    for (const reason of STUCK_REASONS) expect(isStuck(card('question', reason))).toBe(true)
    expect(STUCK_REASONS).toEqual(['failed-runs', 'verify-rounds', 'reporter-silent'])
  })

  it('is nothing else', () => {
    expect(isStuck(null)).toBe(false)
    expect(isStuck(card('question', 'disputed'))).toBe(false)
    expect(isStuck(card('question', 'production'))).toBe(false)
    expect(isStuck(card('brief', 'failed-runs'))).toBe(false)
  })
})

describe('state and status', () => {
  it('maps who has the turn to a state', () => {
    expect(stateOf({ waitingOn: 'owner', stuck: true, hasRun: false })).toBe('stuck')
    expect(stateOf({ waitingOn: 'owner', stuck: false, hasRun: false })).toBe('owner')
    expect(stateOf({ waitingOn: 'agents', stuck: false, hasRun: true })).toBe('agents')
    expect(stateOf({ waitingOn: 'agents', stuck: false, hasRun: false })).toBe('others')
    expect(stateOf({ waitingOn: 'reporter', stuck: false, hasRun: false })).toBe('others')
    expect(stateOf({ waitingOn: 'nobody', stuck: false, hasRun: false })).toBe('none')
  })

  it('names one status per situation', () => {
    const status = (extra: Partial<StatusInput>) => statusOf({ ...base, ...extra })
    expect(status({})).toBe('building')
    expect(status({ claimed: false })).toBe('queued')
    expect(status({ stage: 'verify', claimed: false })).toBe('queued')
    expect(status({ stage: 'verify', hasRun: false, claimed: false })).toBe('waiting-for-checks')
    expect(status({ stage: 'verify' })).toBe('verifying')
    expect(status({ stage: 'verify', reviewer: true })).toBe('reviewing')
    expect(status({ stage: 'verify', reviewer: true, claimed: false })).toBe('queued')
    expect(status({ stage: 'ship', hasRun: false, claimed: false })).toBe('waiting-for-deploy')
    expect(status({ waitingOn: 'reporter', stage: 'intake', hasRun: false })).toBe('reporter-asked')
    expect(status({ waitingOn: 'reporter', stage: 'intake', hasRun: false, questionDrafted: true })).toBe(
      'question-drafted',
    )
    expect(status({ waitingOn: 'owner', card: card('brief', 'backlog') })).toBe('brief-needs-approval')
    expect(status({ waitingOn: 'owner', card: card('result', 'result') })).toBe('result-ready')
    expect(status({ waitingOn: 'owner', card: card('question', 'disputed') })).toBe('question')
    expect(status({ waitingOn: 'owner', card: card('question', 'verify-rounds') })).toBe('verify-rounds')
    expect(status({ waitingOn: 'nobody', parked: 'limit' })).toBe('parked')
    expect(status({ waitingOn: 'nobody', stage: 'done', ended: 'accepted' })).toBe('accepted')
    expect(status({ waitingOn: 'nobody', stage: 'done', ended: 'closed' })).toBe('closed')
  })
})

describe('a run no session will claim', () => {
  const status = (extra: Partial<StatusInput>) => statusOf({ ...base, stage: 'verify', reviewer: true, ...extra })

  it('is reviewing only once claimed', () => {
    expect(status({})).toBe('reviewing')
    expect(status({ claimed: false })).toBe('queued')
  })

  it('is waiting for a session when queued and none is connected', () => {
    expect(status({ claimed: false, noSession: true })).toBe('waiting-for-session')
    expect(statusOf({ ...base, claimed: false, noSession: true })).toBe('waiting-for-session')
  })

  it('stays what it was when claimed or when something else comes first', () => {
    expect(status({ noSession: true })).toBe('reviewing')
    expect(status({ claimed: false, noSession: true, parked: 'limit' })).toBe('parked')
  })
})

describe('event labels', () => {
  it('gives every event type a plain sentence', () => {
    for (const [type, data] of Object.entries(SAMPLES)) {
      const label = labelOf(parseEvent({ type, data }))
      expect(label, type).toMatch(/^[A-Z][^.]*\S$/)
      expect(label).not.toContain(type)
    }
  })

  it('says what happened', () => {
    expect(labelOf(parseEvent({ type: 'build.submitted', data: SAMPLES['build.submitted'] }))).toBe(
      'A patch was submitted as pull request #12',
    )
    expect(labelOf(parseEvent({ type: 'ticket.closed', data: { reason: 'closed-on-forge' } }))).toBe(
      'The issue was closed on the forge',
    )
  })
})

describe('the review words', () => {
  it('names the review run Review and the verifier run as before', () => {
    expect(STATUS_WORDS.reviewing.word).toBe('Reviewing')
    expect(STATUS_WORDS.verifying.word).toBe('Verifying')
  })

  it('counts the findings of a review in the Activity words', () => {
    const data = { runId: 'r1', patchId: 'p1', headSha: 'h1' }
    const label = (findings: number) => labelOf(parseEvent({ type: 'review.submitted', data: { ...data, findings } }))
    expect(label(0)).toBe('The reviewer found nothing')
    expect(label(1)).toBe('The reviewer found 1 finding')
    expect(label(3)).toBe('The reviewer found 3 findings')
  })
})

describe('waiting on the author', () => {
  it('is its own status and counts as waiting on others', () => {
    expect(stateOf({ waitingOn: 'author', stuck: false, hasRun: false })).toBe('others')
    expect(statusOf({ ...base, stage: 'verify', waitingOn: 'author', hasRun: false, claimed: false })).toBe(
      'waiting-on-author',
    )
  })
})
