import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it, mock } from 'bun:test'
import { DecisionCard } from '../../src/app/(app)/components/inbox/DecisionCard'
import type { Pending, Staged } from '../../src/app/(app)/components/inbox/use-pending-decisions'
import { decisionOf } from '../../src/app/(app)/lib/inbox-decision'
import type { ThreadSource } from '../../src/app/(app)/lib/inbox-thread'
import type { StoredCard } from '../../src/core/record/store'
import { emptyRecord } from '../../src/core/record/schema'
import { cardOf, need, criterion, source, sourceOf } from '../helpers/ticket-source'

void mock.module('../../src/app/(app)/(shell)/tickets/refine-actions', () => ({
  answerBriefQuestion: mock(),
  commentOnMockup: mock(),
  retryRefinement: mock(),
}))

afterEach(cleanup)

const pendingOf = (staged: Record<string, Staged> = {}) => ({
  staged,
  stage: mock<Pending['stage']>(),
  undo: mock<Pending['undo']>(),
  flush: mock<Pending['flush']>(),
})

const show = (
  card: StoredCard,
  pending = pendingOf(),
  extra: Partial<ThreadSource> = {},
  onOwn: ((text: string) => void) | undefined = undefined,
) => {
  const model = need(decisionOf(sourceOf(card, extra)))
  render(createElement(DecisionCard, { model, pending, ...(onOwn ? { onOwn } : {}) }))
  return { model, pending }
}

const brief = cardOf('brief', 'one-way-door', [], 2)

const answer = () => screen.getByRole('button', { name: 'Answer' })

describe('decision card', () => {
  it('preselects the recommended option and stages it with its receipt', () => {
    const { pending } = show(brief)
    const approve = screen.getByRole('radio', { name: /Approve Brief \(Recommended\)/ })
    expect(approve.getAttribute('aria-checked')).toBe('true')
    expect(screen.getByText('Recommended')).toBeTruthy()
    fireEvent.click(answer())
    expect(pending.stage.mock.calls[0]?.[0]).toMatchObject({
      receipt: 'Brief approved',
      input: { recordId: 126, ask: 'brief', seq: 2, choice: 'approve' },
    })
  })

  it('shows the note field for changes and needs text before it stages', () => {
    const { pending } = show(brief)
    fireEvent.click(screen.getByRole('radio', { name: /Request changes/ }))
    expect((answer() as HTMLButtonElement).disabled).toBe(true)
    fireEvent.change(screen.getByRole('textbox'), { target: { value: 'Drop c3' } })
    fireEvent.click(answer())
    expect(pending.stage.mock.calls[0]?.[0]).toMatchObject({
      input: { choice: 'request-changes', note: 'Drop c3' },
    })
  })

  it('sends the recommended criteria of the picker and lets the owner change them', () => {
    const record = {
      ...emptyRecord(source, 'change'),
      criteria: [criterion('c1', 'met'), criterion('c2', 'missing'), criterion('c3', 'missing')],
    }
    const card = cardOf('question', 'verify-rounds', ['drop-criteria', 'accept-anyway'], 4)
    const { pending } = show(card, pendingOf(), { record })
    fireEvent.click(screen.getByRole('checkbox', { name: /c3/ }))
    fireEvent.click(answer())
    expect(pending.stage.mock.calls[0]?.[0]).toMatchObject({
      receipt: 'Dropped c2',
      input: { choice: 'drop-criteria', criteria: ['c2'] },
    })
  })

  it('collapses to the receipt with Undo once decided', () => {
    const staged: Record<string, Staged> = {
      '126:brief:2': { key: '126:brief:2', recordId: 126, number: 928, receipt: 'Brief approved', input: {} },
    }
    const { pending } = show(brief, pendingOf(staged))
    expect(screen.getByText('Brief approved')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    expect(pending.undo).toHaveBeenCalledWith('126:brief:2')
  })
})

describe('your own answer on a decision card', () => {
  it('passes the words on and decides nothing', () => {
    const onOwn = mock()
    const { pending } = show(brief, pendingOf(), {}, onOwn)
    fireEvent.change(screen.getByLabelText('Your own answer text'), { target: { value: 'Name it after the customer' } })
    expect((screen.getByRole('radio', { name: 'Your own answer' })).getAttribute('aria-checked')).toBe('true')
    fireEvent.click(answer())
    expect(onOwn).toHaveBeenCalledWith('Name it after the customer')
    expect(pending.stage).not.toHaveBeenCalled()
    expect(screen.getByRole('radio', { name: /Approve Brief/ }).getAttribute('aria-checked')).toBe('true')
  })

  it('needs words before Answer works', () => {
    show(brief, pendingOf(), {}, mock())
    fireEvent.click(screen.getByRole('radio', { name: 'Your own answer' }))
    expect((answer() as HTMLButtonElement).disabled).toBe(true)
  })

  it('is left out of an agent question that already has its own-answer option', () => {
    const card = cardOf('question', 'agent', ['a', 'b', 'own-answer'], 1)
    show(card, pendingOf(), {}, mock())
    expect(screen.queryByLabelText('Your own answer text')).toBeNull()
    expect(screen.getByRole('radio', { name: /None of these, my answer:/ })).toBeTruthy()
  })
})
