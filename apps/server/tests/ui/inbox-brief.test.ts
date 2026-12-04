import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it, mock } from 'bun:test'
import { AskCard } from '../../src/app/(app)/components/inbox/brief/AskCard'
import { BriefChatContext, type BriefChat } from '../../src/app/(app)/components/inbox/brief/brief-chat'
import { briefOf } from '../../src/app/(app)/lib/inbox-brief'
import { threadOf } from '../../src/app/(app)/lib/inbox-thread'
import { NO_REFINEMENT } from '../../src/core/refine/view'
import { emptyRecord, type TicketRecord } from '../../src/core/record/schema'
import { cardOf, need, refsOf, source, sourceOf } from '../helpers/ticket-source'

void mock.module('../../src/app/(app)/(shell)/tickets/refine-actions', () => ({
  answerBriefQuestion: mock(),
  commentOnMockup: mock(),
  retryRefinement: mock(),
}))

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

const chatOf = (answer = mock(), approveAsIs = mock()): BriefChat => ({
  busy: false,
  sending: null,
  flash: null,
  answer,
  retry: mock(),
  comment: mock(),
  focus: mock(),
  approveAsIs,
  approval: null,
})

const lastTool = (model: ReturnType<typeof thread>) => {
  const part = model.messages.at(-1)?.content
  return typeof part === 'object' && part[0]?.type === 'tool-call' ? part[0].toolName : null
}

describe('brief chat model', () => {
  it('asks only the open decisions, each about the Brief part it names', () => {
    const { asks } = briefOf({ record: recordOf(), mockups: [], noMockup: false, refinement: NO_REFINEMENT })
    const placed = asks.map((ask) => [ask.id, ask.index, ask.total])
    expect(placed).toEqual([['d1', 0, 2], ['d2', 1, 2]])
    expect(asks[0]).toMatchObject({ ref: 'step2', refLabel: 'Plan step 2', topics: null })
    expect(asks[0]?.options[0]).toMatchObject({ label: 'Disk', detail: 'Write it to local disk' })
    expect(asks[1]).toMatchObject({ ref: 'goal', refLabel: 'Goal' })
  })

  it('uses the part and the reason the factory gave for a question it asked itself', () => {
    const asked = { ...NAMING, id: 'd4', part: 'risk', why: 'Risk is a two-way door.' }
    const record = { ...recordOf(), decisions: [asked] }
    const { asks } = briefOf({ record, mockups: [], noMockup: false, refinement: NO_REFINEMENT })
    expect(asks[0]).toMatchObject({ ref: 'risk', refLabel: 'Risk', why: 'Risk is a two-way door.' })
  })

  it('shows one question at a time and the approval only when nothing is open', () => {
    expect(thread().decision?.answers.map((answer) => answer.id)).toEqual(['d1', 'd2'])
    expect(thread().decision?.options.map((o) => o.label)).toContain('Send back')
    expect(lastTool(thread())).toBe('brief_question')
    const settled = { ...recordOf(), decisions: [SETTLED] }
    expect(lastTool(threadOf(sourceOf(brief(), { record: settled }), refsOf(), [], 'brief'))).toBe('decision')
  })

  it('marks what the latest turn changed and lists what it removed', () => {
    const refinement = {
      ...NO_REFINEMENT,
      marks: [
        { part: 'criteria' as const, ref: 'c1', kind: 'changed' as const, old: 'Before.' },
        { part: 'plan' as const, ref: 'plan-removed-1', kind: 'removed' as const, old: 'Read the config.' },
      ],
    }
    const model = briefOf({ record: recordOf(), mockups: [], noMockup: false, refinement })
    expect(model.marks).toEqual({ c1: { kind: 'changed', old: 'Before.' } })
    expect(model.removed).toEqual([
      { part: 'plan', id: 'plan-removed-1', text: 'Read the config.', label: 'Removed: Plan step 1' },
    ])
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
    const answer = mock()
    render(createElement(BriefChatContext.Provider, { value: chatOf(answer) }, createElement(AskCard, { ask: ask() })))
    expect(answer).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Answer' }))
    expect(answer).toHaveBeenCalledWith(expect.objectContaining({ id: 'd1' }), { option: 'bucket' })
  })

  it('needs text for an own answer and sends it trimmed', () => {
    const answer = mock()
    render(createElement(BriefChatContext.Provider, { value: chatOf(answer) }, createElement(AskCard, { ask: ask() })))
    fireEvent.click(screen.getByRole('radio', { name: 'Your own answer' }))
    const send = screen.getByRole<HTMLButtonElement>('button', { name: 'Answer' })
    expect(send.disabled).toBe(true)
    fireEvent.change(screen.getByLabelText('Your own answer text'), { target: { value: '  In memory  ' } })
    fireEvent.click(send)
    expect(answer).toHaveBeenCalledWith(expect.objectContaining({ id: 'd1' }), { own: 'In memory' })
  })

  it('names the open topics instead of a count and keeps Approve as it is on every question', () => {
    const approveAsIs = mock()
    const named = { ...ask(), topics: ['scope', 'rollout'] }
    const chat = chatOf(mock(), approveAsIs)
    render(createElement(BriefChatContext.Provider, { value: chat }, createElement(AskCard, { ask: named })))
    expect(screen.getByText('2 open topics: scope, rollout')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Approve as it is' }))
    expect(approveAsIs).toHaveBeenCalled()
  })
})
