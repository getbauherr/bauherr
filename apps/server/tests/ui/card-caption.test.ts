import { describe, expect, it } from 'bun:test'
import type { BoardCard } from '../../src/core/views/board'
import { backLine, captionOf, sinceOf, staleLine } from '../../src/app/(app)/components/factory/card-caption'

const card = (patch: Partial<BoardCard> = {}): BoardCard => ({
  recordId: 1,
  number: 7,
  repo: 'acme/app',
  title: 'Show the version',
  product: { id: 1, name: 'App' },
  stage: 'build',
  waitingOn: 'agents',
  state: 'agents',
  status: 'building',
  detail: null,
  enteredAt: '2026-01-01T12:00:00.000Z',
  run: null,
  rank: 0,
  cardKind: null,
  cardReason: null,
  parkedReason: null,
  closedAs: null,
  criteria: null,
  adopted: null,
  noSession: null,
  progress: null,
  silentMinutes: null,
  backFrom: null,
  relations: null,
  ...patch,
})

describe('the meta line of a card', () => {
  it('says how long a working run has been silent', () => {
    expect(staleLine(card({ silentMinutes: 12 }))).toBe('no sign of life for 12 min')
    expect(staleLine(card())).toBeNull()
  })

  it('says which stage the ticket came back from', () => {
    const backFrom = { stage: 'verify' as const, at: '2026-01-01T12:05:00.000Z' }
    expect(backLine(card({ backFrom }))).toBe('back from Verify')
    expect(captionOf(card({ backFrom }))).toBe('back from Verify')
    expect(backLine(card())).toBeNull()
  })

  it('puts the silence before the last step the run reported', () => {
    expect(captionOf(card({ silentMinutes: 12, detail: 'bun test' }))).toBe('no sign of life for 12 min · bun test')
  })

  it('counts the time from the move back when that is newer than the stage entry', () => {
    const backFrom = { stage: 'verify' as const, at: '2026-01-01T12:05:00.000Z' }
    expect(sinceOf(card({ backFrom }))).toBe(backFrom.at)
    expect(sinceOf(card())).toBe('2026-01-01T12:00:00.000Z')
  })

  it('shows the text of a typed step instead of its JSON', () => {
    expect(captionOf(card({ detail: '{"text":"Reading the plan","kind":"read"}' }))).toBe('Reading the plan')
  })
})
