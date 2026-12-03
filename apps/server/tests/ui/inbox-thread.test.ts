import { describe, expect, it } from 'bun:test'
import { decisionOf } from '../../src/app/(app)/lib/inbox-decision'
import { threadOf } from '../../src/app/(app)/lib/inbox-thread'
import { cardOf, need, criterion, refsOf, source, sourceOf } from '../helpers/ticket-source'
import { emptyRecord } from '../../src/core/record/schema'

const brief = cardOf('brief', 'one-way-door', [], 2)
const event = (id: number, actor: 'owner' | 'factory', label: string) => ({
  id,
  type: 'brief.approved' as const,
  actor,
  at: new Date().toISOString(),
  label,
  kind: 'other' as const,
  tone: 'neutral' as const,
  state: null,
  enters: null,
})

const textOf = (message: { content: unknown }): string =>
  Array.isArray(message.content) ? message.content.map((part: { text?: string }) => part.text ?? '').join('') : ''

describe('thread of a ticket', () => {
  it('omits what you decided before when the owner decided nothing', () => {
    const view = sourceOf(null, { events: [event(1, 'factory', 'Approved by rule')] })
    const thread = threadOf(view, refsOf(), [], 'brief')
    expect(thread.messages.map((m) => m.id)).toEqual(['status-126'])
    expect(thread.decision).toBeNull()
  })

  it('lists owner decisions as you and puts the pending decision last', () => {
    const view = sourceOf(brief, { events: [event(1, 'owner', 'The owner approved the Brief')] })
    const thread = threadOf(view, refsOf(), [], 'brief')
    expect(textOf(thread.messages[0])).toContain('What you decided before')
    expect(textOf(thread.messages[0])).toContain('You approved the Brief')
    expect(thread.messages.at(-1)?.id).toBe(`ask-${thread.decision?.key}`)
  })

  it('keeps the card where it was asked and puts later messages after it', () => {
    const asked = { ...event(1, 'factory', 'Brief ready'), at: '2026-11-27T10:00:00.000Z' }
    const steer = [
      { id: 1, role: 'user' as const, text: 'Before', createdAt: '2026-11-27T09:00:00.000Z', files: [] },
      { id: 2, role: 'user' as const, text: 'After', createdAt: '2026-11-27T11:00:00.000Z', files: [] },
      { id: 3, role: 'assistant' as const, text: 'Reply', createdAt: '2026-11-27T11:00:01.000Z', files: [] },
    ]
    const source = sourceOf(cardOf('brief', 'one-way-door', [], 1), { events: [asked] })
    const thread = threadOf(source, refsOf(), steer, 'brief')
    expect(thread.messages.map((m) => m.id)).toEqual(['steer-1', `ask-${thread.decision?.key}`, 'steer-2', 'steer-3'])
  })

  it('suggests a question for a card and none beside a Brief, whose chat asks its own', () => {
    expect(threadOf(sourceOf(brief), refsOf(), [], 'brief').suggestions).toEqual([])
    const card = cardOf('result', 'ready', ['accept', 'send-back'])
    const result = threadOf(sourceOf(card, { stage: 'verify' }), refsOf(), [], 'result')
    expect(result.suggestions.length).toBeGreaterThan(0)
  })

  it('lists a Result the factory accepted apart from what the owner decided', () => {
    const accepted = {
      ...event(2, 'factory', 'Accepted by the factory: two-way, 4/4 met, send-back 6 %'),
      type: 'result.accepted' as const,
    }
    const events = [event(1, 'owner', 'The owner approved the Brief'), accepted]
    const thread = threadOf(sourceOf(null, { events }), refsOf(), [], 'brief')
    expect(thread.messages.map((m) => m.id)).toEqual(['decided-126', 'factory-126', 'status-126'])
    expect(textOf(thread.messages[0])).not.toContain('Accepted by the factory')
    expect(textOf(thread.messages[1])).toContain('Accepted by the factory: two-way, 4/4 met, send-back 6 %')
  })

  it('links every #ref to its ticket page', () => {
    const view = sourceOf(null, { events: [event(1, 'owner', 'The owner moved #12 ahead of #99')] })
    const text = textOf(threadOf(view, refsOf({ recordId: 7, number: 12 }), [], 'brief').messages[0])
    expect(text).toContain('[`#12`](/tickets/7)')
    expect(text).toContain('#99')
    expect(text).not.toContain('(/tickets/99)')
  })

  it('shows comments of the owner as your messages, before the current status', () => {
    const comments = [{ id: 5, at: '', author: 'Me', role: 'bauherr' as const, text: 'Please check c3', files: [] }]
    const ids = threadOf(sourceOf(null, { comments }), refsOf(), [], 'brief').messages.map((m) => m.id)
    expect(ids).toEqual(['comment-5', 'status-126'])
  })

  it('offers no Retry on a failed refinement once the ticket is closed', () => {
    const from = { kind: 'answer' as const, ref: 'c6', text: 'Yes: required', decisionId: 'd3' }
    const failed = [{ id: 9, at: '2026-12-02T15:03:52Z', from, reason: 'no gateway', unreachable: false }]
    const refinement = { turns: [], failed, topics: null, marks: [], changes: [], pins: [] }
    const view = sourceOf(null, { refinement, closedAs: 'discarded' })
    const [card, status] = threadOf(view, refsOf(), [], 'brief').messages
    const [part] = card.content as readonly { args?: unknown }[]
    expect(part?.args).toMatchObject({ id: 9, closed: true })
    expect(textOf(status)).toBe('Discarded. Nothing needs you right now.')
  })
})

describe('decision model', () => {
  it('has exactly one primary, a ghost discard and a note for changes', () => {
    const model = need(decisionOf(sourceOf(brief)))
    expect(model.options.filter((o) => o.tier === 'primary').map((o) => o.choice)).toEqual(['approve'])
    expect(model.options.find((o) => o.choice === 'discard')?.tier).toBe('ghost')
    expect(model.options.find((o) => o.choice === 'request-changes')?.note?.required).toBe(true)
    expect(model.criteria).toBeNull()
  })

  it('renders the criteria picker with the unmet criteria ticked when drop-criteria is offered', () => {
    const record = {
      ...emptyRecord(source, 'change'),
      criteria: [criterion('c1', 'met'), criterion('c2', 'missing')],
      dropped: [{ id: 'c3', text: 'Criterion c3', note: 'out of scope' }],
    }
    const card = cardOf('question', 'verify-rounds', ['drop-criteria', 'accept-anyway', 'one-more-round', 'discard'])
    const model = need(decisionOf(sourceOf(card, { record })))
    expect(model.options.filter((o) => o.tier === 'primary').map((o) => o.choice)).toEqual(['drop-criteria'])
    expect(model.criteria).toEqual({
      active: [{ id: 'c1', text: 'Criterion c1' }, { id: 'c2', text: 'Criterion c2' }],
      dropped: [{ id: 'c3', text: 'Criterion c3' }],
      suggested: ['c2'],
    })
  })

  it('does not offer criteria options before the factory sends them', () => {
    const card = cardOf('question', 'verify-rounds', ['one-more-round', 'discard'])
    const model = need(decisionOf(sourceOf(card)))
    expect(model.criteria).toBeNull()
    expect(model.options.map((o) => o.tier)).toEqual(['primary', 'ghost'])
  })
})
