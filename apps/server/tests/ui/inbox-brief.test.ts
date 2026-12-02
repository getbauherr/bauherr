import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AskCard } from '../../src/app/(app)/components/inbox/brief/AskCard'
import {
  BriefChatContext,
  withBrief,
  type BriefChat,
} from '../../src/app/(app)/components/inbox/brief/brief-chat'
import { briefOf } from '../../src/app/(app)/lib/inbox-brief'
import { threadOf } from '../../src/app/(app)/lib/inbox-thread'
import { emptyRecord, type TicketRecord } from '../../src/core/record/schema'
import { cardOf, need, refsOf, source, sourceOf } from '../helpers/ticket-source'

afterEach(cleanup)

const STORAGE = {
  id: 'd1',
  question: 'Stream the file to disk or to object storage?',
  options: [
    { id: 'disk', label: 'Disk', preview: 'Write it to local disk: simple, but the disk can fill up.' },
    { id: 'bucket', label: 'Object storage', preview: 'Stream it to a bucket.' },
  ],
  recommended: 'bucket',
}

const NAMING = {
  id: 'd2',
  question: 'Name the file after the date or the report?',
  options: [
    { id: 'date', label: 'The date' },
    { id: 'report', label: 'The report' },
  ],
  recommended: 'report',
}

const SETTLED = { ...NAMING, id: 'd3', answer: 'date', by: 'factory' as const, at: '2026-12-01T10:00:00Z' }

const recordOf = (): TicketRecord => ({
  ...emptyRecord(source, 'change'),
  goal: 'Exports finish instead of timing out.',
  criteria: [
    { id: 'c1', text: 'An export completes.', verify: { kind: 'test', how: 'a test' }, status: 'open', proof: [] },
  ],
  plan: { steps: ['Read the config.', 'Stream the export to the storage.'] },
  decisions: [STORAGE, NAMING, SETTLED],
})

const brief = () => cardOf('brief', 'open-decision', ['approve', 'request-changes', 'discard'], 3)
const view = () => sourceOf(brief(), { record: recordOf() })
const thread = () => threadOf(view(), refsOf(), [], 'brief')

const chatOf = (answer = vi.fn()): BriefChat => ({
  replies: {},
  flash: null,
  answer,
  jump: vi.fn(),
  attach: (staged) => staged,
})

describe('brief chat model', () => {
  it('asks only the open decisions, each about the Brief part it names', () => {
    const { asks } = briefOf({ record: recordOf(), mockups: [], noMockup: false })
    const placed = asks.map((ask) => [ask.id, ask.index, ask.total])
    expect(placed).toEqual([['d1', 0, 2], ['d2', 1, 2]])
    expect(asks[0]).toMatchObject({ part: 'plan', partLabel: 'Plan, step 2' })
    expect(asks[0]?.options[0]).toMatchObject({ label: 'Disk', detail: 'Write it to local disk' })
    expect(asks[1]).toMatchObject({ part: 'goal', partLabel: 'Goal' })
  })

  it('shows one question at a time and the approval only after the last answer', () => {
    const model = thread()
    expect(model.decision?.answers).toEqual([])
    expect(model.decision?.options.map((o) => o.label)).toContain('Send back')
    const lastTool = (replies: Record<string, { option: string }>) => {
      const part = withBrief(model, replies).at(-1)?.content
      return typeof part === 'object' && part[0]?.type === 'tool-call' ? part[0].toolName : null
    }
    expect(lastTool({})).toBe('brief_question')
    expect(lastTool({ d1: { option: 'disk' } })).toBe('brief_question')
    expect(lastTool({ d1: { option: 'disk' }, d2: { option: 'date' } })).toBe('decision')
  })

  it('leaves other decisions without a Brief view', () => {
    const card = cardOf('result', 'ready', ['accept', 'send-back'])
    const result = threadOf(sourceOf(card, { stage: 'verify' }), refsOf(), [], 'result')
    expect(result.brief).toBeNull()
  })
})

describe('ask card', () => {
  const ask = () => need(need(thread().brief).asks[0])

  it('answers with the recommended option by default and writes nothing until Answer', () => {
    const answer = vi.fn()
    render(createElement(BriefChatContext.Provider, { value: chatOf(answer) }, createElement(AskCard, { ask: ask() })))
    expect(answer).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Answer' }))
    expect(answer).toHaveBeenCalledWith('d1', { option: 'bucket' })
  })

  it('needs text for an own answer and sends it trimmed', () => {
    const answer = vi.fn()
    render(createElement(BriefChatContext.Provider, { value: chatOf(answer) }, createElement(AskCard, { ask: ask() })))
    fireEvent.click(screen.getByRole('radio', { name: 'Your own answer' }))
    const send = screen.getByRole<HTMLButtonElement>('button', { name: 'Answer' })
    expect(send.disabled).toBe(true)
    fireEvent.change(screen.getByLabelText('Your own answer text'), { target: { value: '  In memory  ' } })
    fireEvent.click(send)
    expect(answer).toHaveBeenCalledWith('d1', { own: 'In memory' })
  })
})
