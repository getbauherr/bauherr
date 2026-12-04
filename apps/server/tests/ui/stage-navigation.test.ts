import { describe, expect, it } from 'bun:test'
import { legacyTicketUrl } from '../../src/proxy'
import { defaultStage, panelTab, parseStage, showsPanel, stageHref, waitingStage } from '../../src/app/(app)/lib/stage'
import { emptyRecord, type TicketRecord } from '../../src/core/record/schema'
import type { StoredCard } from '../../src/core/record/store'
import { cardOf, source } from '../helpers/ticket-source'

type Stage = 'intake' | 'brief' | 'build' | 'verify' | 'ship' | 'done'

const result: NonNullable<TicketRecord['result']> = {
  changes: [],
  walkthrough: [],
  notVerified: [],
  outline: null,
  cost: { usd: 0, runs: 0, minutes: 0 },
}

type Adopted = { pr: number; author: string } | null

const placed = (card: StoredCard | null, stage: Stage, withResult = false, adopted: Adopted = null) => ({
  card,
  stage,
  adopted,
  record: { ...emptyRecord(source, 'change'), result: withResult ? result : null },
})

describe('stage navigation', () => {
  it('ignores an unknown or future stage query and a retired tab', () => {
    expect(parseStage('now')).toBeNull()
    expect(parseStage(undefined)).toBeNull()
    expect(parseStage('build')).toBe('build')
  })

  it('opens on the stage that waits on the owner', () => {
    expect(defaultStage(placed(cardOf('brief', 'open-decision'), 'brief'))).toBe('brief')
    expect(defaultStage(placed(cardOf('result', 'ready'), 'ship', true))).toBe('verify')
    expect(defaultStage(placed(cardOf('question', 'failed-runs'), 'build'))).toBe('build')
  })

  it('shows Ship when the merge failed, with the question on the Result', () => {
    const view = {
      ...placed(cardOf('question', 'failed-runs'), 'verify', true),
      failures: [{ stage: 'ship' as const, runId: 'merge', reason: 'x' }],
    }
    expect(waitingStage(view)).toBe('ship')
    expect(defaultStage(view)).toBe('ship')
    expect(panelTab(view, 'ship')).toBe('result')
  })

  it('puts a question on Verify late in the run once a Result exists', () => {
    const question = cardOf('question', 'verify-rounds')
    expect(waitingStage(placed(question, 'verify', true))).toBe('verify')
    expect(waitingStage(placed(question, 'verify', false))).toBe('verify')
    expect(waitingStage(placed(null, 'build'))).toBeNull()
  })

  it('opens on the current stage when nothing waits, and a finished ticket on Ship', () => {
    expect(defaultStage(placed(null, 'intake'))).toBe('intake')
    expect(defaultStage(placed(null, 'build'))).toBe('build')
    expect(defaultStage(placed(null, 'verify'))).toBe('verify')
    expect(defaultStage(placed(null, 'done', true))).toBe('ship')
  })

  it('opens an adopted pull request on the first stage of its shorter path', () => {
    expect(defaultStage(placed(null, 'intake', false, { pr: 3, author: 'a' }))).toBe('brief')
  })

  it('maps old tab links to stages and leaves other queries alone', () => {
    const moved = (query: string) => legacyTicketUrl(new URL(`http://x/tickets/7${query}`))?.search ?? null
    expect(moved('?tab=brief')).toBe('?stage=brief')
    expect(moved('?tab=result&proof=c1')).toBe('?proof=c1&stage=verify')
    expect(moved('?tab=activity')).toBe('')
    expect(moved('?tab=now')).toBeNull()
    expect(moved('?stage=build')).toBeNull()
  })

  it('shows the chat panel on any stage that waits on the owner, and not on a quiet Build', () => {
    const question = placed(cardOf('question', 'deploy-stalled'), 'ship')
    expect(showsPanel(question, 'ship', waitingStage(question))).toBe(true)
    expect(showsPanel(placed(null, 'build'), 'build', null)).toBe(false)
  })

  it('addresses a stage by query and the default by the bare path', () => {
    expect(stageHref(7)).toBe('/tickets/7')
    expect(stageHref(7, 'build')).toBe('/tickets/7?stage=build')
  })
})
