import { describe, expect, it } from 'bun:test'
import { landingTab, parseTab, ticketHref, waitingTab } from '../../src/app/(app)/lib/ticket'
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

const placed = (card: StoredCard | null, stage: Stage, withResult = false) => ({
  card,
  stage,
  record: { ...emptyRecord(source, 'change'), result: withResult ? result : null },
})

describe('ticket tabs', () => {
  it('has no Now tab: an old tab=now link lands on the default tab', () => {
    expect(parseTab('now')).toBeNull()
    expect(parseTab('result')).toBe('result')
    expect(parseTab(undefined)).toBeNull()
  })

  it('opens on the tab that waits on the owner', () => {
    expect(landingTab(placed(cardOf('brief', 'open-decision'), 'brief'))).toBe('brief')
    expect(landingTab(placed(cardOf('result', 'ready'), 'verify', true))).toBe('result')
  })

  it('puts a question on Result late in the run once a Result exists, otherwise on Brief', () => {
    const question = cardOf('question', 'verify-rounds')
    expect(waitingTab(placed(question, 'verify', true))).toBe('result')
    expect(waitingTab(placed(question, 'verify', false))).toBe('brief')
    expect(waitingTab(placed(cardOf('question', 'failed-runs'), 'build'))).toBe('brief')
  })

  it('opens on Brief up to Brief and on Result from Build on when nothing waits and a Result exists', () => {
    expect(landingTab(placed(null, 'intake'))).toBe('brief')
    expect(landingTab(placed(null, 'brief', true))).toBe('brief')
    expect(landingTab(placed(null, 'build', true))).toBe('result')
    expect(landingTab(placed(null, 'build', false))).toBe('brief')
  })

  it('addresses a tab by query and the default by the bare path', () => {
    expect(ticketHref(7)).toBe('/tickets/7')
    expect(ticketHref(7, 'activity')).toBe('/tickets/7?tab=activity')
  })
})
