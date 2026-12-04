import { describe, expect, it } from 'bun:test'
import { parseRefine, RefineOutputInvalid } from '../../src/core/refine/output'

const NEXT = {
  ref: 'risk',
  why: 'It is a one-way door.',
  question: 'Ship at once?',
  options: [{ label: 'Yes' }, { label: 'Behind a setting', detail: 'More work.' }],
  recommended: 1,
}

const raw = (body: object, around = '') => `${around}${JSON.stringify(body)}${around}`

describe('the output of a refinement turn', () => {
  it('accepts a question with a patch and fills defaults', () => {
    const out = parseRefine(raw({ reply: 'Changed C2.', status: 'ask', next: NEXT, patch: { goal: 'New goal.' } }))
    expect(out).toMatchObject({ status: 'ask', topics: [], refs: [], patch: { goal: 'New goal.' } })
    expect(out.next?.options).toHaveLength(2)
  })

  it('finds the JSON inside fences and prose', () => {
    expect(parseRefine(raw({ reply: 'Done.', status: 'done' }, '```json\n')).status).toBe('done')
  })

  it('needs a next question for ask and refuses one for done', () => {
    expect(() => parseRefine(raw({ reply: 'x', status: 'ask' }))).toThrow(/next/)
    expect(() => parseRefine(raw({ reply: 'x', status: 'done', next: NEXT }))).toThrow(/next/)
  })

  it('points the recommendation at an existing option', () => {
    const next = { ...NEXT, recommended: 3 }
    expect(() => parseRefine(raw({ reply: 'x', status: 'ask', next }))).toThrow(/recommended/)
  })

  it('refuses a rewrite that also carries a patch', () => {
    expect(() => parseRefine(raw({ reply: 'x', status: 'rewrite', patch: { goal: 'g' } }))).toThrow(/patch/)
    expect(parseRefine(raw({ reply: 'Starting over.', status: 'rewrite' })).status).toBe('rewrite')
  })

  it('refuses refs, mockups and criteria the Brief cannot hold', () => {
    expect(() => parseRefine(raw({ reply: 'x', status: 'done', refs: ['everything'] }))).toThrow(RefineOutputInvalid)
    const page = raw({ reply: 'x', status: 'done', patch: { mockup: '<p>no page</p>' } })
    expect(() => parseRefine(page)).toThrow(/mockup/)
    const tooMany = { add: Array.from({ length: 4 }, () => ({ text: 't', verify: { kind: 'test', how: 'h' } })) }
    const many = raw({ reply: 'x', status: 'done', patch: { criteria: tooMany } })
    expect(() => parseRefine(many)).toThrow(RefineOutputInvalid)
  })

  it('refuses text without JSON, broken JSON and an empty reply', () => {
    expect(() => parseRefine('I would ask about the rollout.')).toThrow(/JSON object/)
    expect(() => parseRefine('{"reply": }')).toThrow(/not valid JSON/)
    expect(() => parseRefine(raw({ reply: '  ', status: 'done' }))).toThrow(/reply/)
  })
})
