import { describe, expect, it } from 'bun:test'
import {
  INBOX_PAGE,
  mergeRows,
  neighbour,
  pagingOf,
  rowOf,
  waitsOf,
  type InboxRow,
} from '../../src/app/(app)/lib/inbox-entries'
import type { BoardCard } from '../../src/core/views/board'
import type { InboxChunk } from '../../src/core/views/inbox'

const card = (
  recordId: number,
  cardKind: BoardCard['cardKind'] = 'brief',
  cardReason: string | null = null,
): BoardCard => ({
  recordId,
  number: recordId + 800,
  repo: 'acme/app',
  title: `Ticket ${recordId}`,
  product: { id: 1, name: 'App' },
  stage: 'brief',
  waitingOn: 'owner',
  state: 'owner',
  status: 'brief-needs-approval',
  detail: null,
  enteredAt: '2026-11-27T10:00:00.000Z',
  run: null,
  rank: 0,
  cardKind,
  cardReason,
  parkedReason: null,
  closedAs: null,
  criteria: null,
  adopted: null,
  noSession: null,
  progress: null,
  silentMinutes: null,
  backFrom: null,
  relations: null,
})

describe('inbox rows', () => {
  it('say what waits: Brief, Result, Question, or Failed for failed runs', () => {
    expect(waitsOf(card(1, 'brief'))).toBe('Brief')
    expect(waitsOf(card(1, 'result'))).toBe('Result')
    expect(waitsOf(card(1, 'question', 'verify-rounds'))).toBe('Question')
    expect(waitsOf(card(1, 'question', 'failed-runs'))).toBe('Failed')
    const noSession = { role: 'reviewer', since: '2026-11-27T10:00:00.000Z' }
    expect(waitsOf({ ...card(1, null), noSession })).toBe('Session')
  })

  it('link to the ticket and carry its number, Product and age', () => {
    expect(rowOf(card(7, 'result'))).toEqual({
      id: '7',
      number: 807,
      title: 'Ticket 7',
      product: 'App',
      waits: 'Result',
      sentence: null,
      since: '2026-11-27T10:00:00.000Z',
      href: '/tickets/7',
    })
  })

  const rows: InboxRow[] = [1, 2, 3].map((id) => rowOf(card(id)))

  it('moves with j and k and stops at the ends', () => {
    expect(neighbour(rows, '1', 1)).toBe('2')
    expect(neighbour(rows, '1', -1)).toBe('1')
    expect(neighbour(rows, '3', 1)).toBe('3')
    expect(neighbour(rows, null, 1)).toBe('1')
    expect(neighbour([], null, 1)).toBeNull()
  })

  it('keeps loaded chunks after the first rows without duplicates', () => {
    const merged = mergeRows(rows, [...rows.slice(2), rowOf(card(4))])
    expect(merged.map((row) => row.id)).toEqual(['1', '2', '3', '4'])
  })
})

describe('inbox paging', () => {
  const cursor = { updatedAt: '2026-11-27T10:00:00.000Z', id: 1, blocked: false }
  const chunk = (count: number): InboxChunk => ({
    cards: Array.from({ length: count }, (_, i) => card(i + 1)),
    total: count + 10,
    cursor,
  })

  it('offers Show more after a full page only', () => {
    expect(pagingOf(chunk(INBOX_PAGE)).cursor).toEqual(cursor)
    expect(pagingOf(chunk(INBOX_PAGE - 1)).cursor).toBeNull()
    expect(pagingOf(chunk(INBOX_PAGE))).toMatchObject({ shown: INBOX_PAGE, total: INBOX_PAGE + 10 })
  })
})
