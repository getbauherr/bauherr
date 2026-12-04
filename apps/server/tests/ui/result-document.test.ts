import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it, mock } from 'bun:test'
import { ResultDocument } from '../../src/app/(app)/components/ticket/ResultDocument'
import { toneOf } from '../../src/app/(app)/components/ticket/Terminal'
import { askedCriterion, resultModelOf, summaryOf, type ResultModel } from '../../src/app/(app)/lib/ticket-result'
import type { Criterion } from '../../src/core/record/schema'
import { emptyRecord } from '../../src/core/record/schema'
import { criterion, source } from '../helpers/ticket-source'

void mock.module('../../src/app/(app)/(shell)/tickets/refine-actions', () => ({
  answerBriefQuestion: mock(),
  commentOnMockup: mock(),
  retryRefinement: mock(),
}))

afterEach(cleanup)

const LONG = Array.from({ length: 12 }, (_, i) => (i === 0 ? '$ bun test' : `line ${i}`)).join('\n')

const model = (open: string[]): ResultModel => ({
  summary: 'It works.',
  criteria: [
    { id: 'c1', text: 'First one', status: 'met', verify: { kind: 'command', how: 'run it' }, proofs: [] },
    {
      id: 'c2',
      text: 'Second one',
      status: 'missing',
      verify: { kind: 'test', how: 'a test' },
      proofs: [{ id: 1, kind: 'output', body: LONG, url: null, attachment: null }],
    },
  ],
  open,
  asked: null,
  pairs: [],
  changes: [],
  walkthrough: [],
  notVerified: [],
  factory: [],
})

describe('result document', () => {
  it('collapses each criterion to one line with its number, text and Met or Not met', () => {
    render(createElement(ResultDocument, { model: model([]) }))
    expect(screen.getByText('C1')).toBeTruthy()
    expect(screen.getByText('✓ Met')).toBeTruthy()
    expect(screen.getByText('× Not met')).toBeTruthy()
    expect(screen.queryByLabelText('Proof output')).toBeNull()
  })

  it('opens a criterion on click and cuts long output to the last 8 lines with Show all', () => {
    render(createElement(ResultDocument, { model: model([]) }))
    fireEvent.click(screen.getByRole('button', { name: /C2/ }))
    const output = screen.getByLabelText('Proof output')
    expect(output.textContent).not.toContain('$ bun test')
    expect(output.textContent).toContain('line 11')
    fireEvent.click(screen.getByRole('button', { name: 'Show all 12 lines' }))
    expect(screen.getByLabelText('Proof output').textContent).toContain('$ bun test')
  })

  it('starts the listed criteria open', () => {
    render(createElement(ResultDocument, { model: model(['c2']) }))
    expect(screen.getByLabelText('Proof output')).toBeTruthy()
  })
})

describe('terminal output tones', () => {
  it('dims prompts and colours pass, fail and warning lines', () => {
    expect(toneOf('$ bun test')).toBe('prompt')
    expect(toneOf('12 passed')).toBe('pass')
    expect(toneOf('2 failed')).toBe('fail')
    expect(toneOf('0 failed, 12 passed')).toBe('pass')
    expect(toneOf('warning: slow')).toBe('warn')
    expect(toneOf('plain')).toBe('plain')
  })
})

describe('result model', () => {
  it('summarises in three sentences and falls back to the goal', () => {
    expect(summaryOf('One. Two. Three. Four.', 'Goal.')).toBe('One. Two. Three.')
    expect(summaryOf('  ', 'The goal.')).toBe('The goal.')
  })

  it('finds the criterion a question names', () => {
    const rows: Criterion[] = [criterion('c1', 'met'), criterion('c5', 'open')]
    expect(askedCriterion(rows, 'Is criterion C5 enough?')).toBe('c5')
    expect(askedCriterion(rows, 'Is this enough?')).toBeNull()
  })

  it('opens the criteria that are not met, the asked one and the requested proof', () => {
    const record = {
      ...emptyRecord(source, 'change'),
      criteria: [
        criterion('c1', 'met'),
        criterion('c2', 'missing'),
        criterion('c3', 'met'),
        criterion('c4', 'waived'),
      ],
    }
    const card = { card: 'result' as const, reason: 'ready', options: [], seq: 1, text: 'About c1' }
    expect(resultModelOf({ record, card, proofs: [], pairs: [] }, 'c3').open).toEqual(['c1', 'c2', 'c3'])
  })
})
