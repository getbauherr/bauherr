import { describe, expect, it } from 'vitest'
import { defaultStage, legacyStage, parseStage, stageHref, waitingStage } from '../../src/app/(app)/lib/stage'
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

  it('maps old tab links to stages', () => {
    expect(legacyStage('brief', placed(null, 'build'))).toBe('brief')
    expect(legacyStage('result', placed(null, 'build'))).toBe('verify')
    expect(legacyStage('activity', placed(null, 'build'))).toBe('build')
    expect(legacyStage('activity', placed(null, 'done'))).toBe('ship')
    expect(legacyStage('now', placed(null, 'build'))).toBeNull()
    expect(legacyStage(undefined, placed(null, 'build'))).toBeNull()
  })

  it('addresses a stage by query and the default by the bare path', () => {
    expect(stageHref(7)).toBe('/tickets/7')
    expect(stageHref(7, 'build')).toBe('/tickets/7?stage=build')
  })
})
