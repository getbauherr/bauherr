import { describe, expect, it } from 'bun:test'
import { applyBriefPatch, changesOf, PatchRefused, refsOf, type BriefPatch } from '../../src/core/refine/patch'
import { displayRef, refLabel } from '../../src/core/refine/refs'
import { briefed, criterion } from './fixtures'

const record = () => briefed({ plan: { steps: ['One.', 'Two.', 'Three.'] }, outOfScope: ['Alpha.', 'Beta.'] })
const apply = (patch: BriefPatch) => applyBriefPatch(record(), patch)

describe('applying a Brief patch to a record', () => {
  it('changes the text of a criterion and keeps the old text on the mark', () => {
    const { fields, marks } = apply({ criteria: { change: [{ id: 'c2', text: 'Reworded.' }] } })
    expect(fields.criteria?.map((c) => c.text)).toEqual([criterion(1).text, 'Reworded.', criterion(3).text])
    expect(marks).toEqual([{ part: 'criteria', ref: 'c2', kind: 'changed', old: criterion(2).text }])
  })

  it('gives an added criterion the next id and open status, even after a removal', () => {
    const verify = { kind: 'test' as const, how: 'a test' }
    const { fields, marks } = apply({ criteria: { remove: ['c3'], add: [{ text: 'New.', verify }] } })
    expect(fields.criteria?.map((c) => c.id)).toEqual(['c1', 'c2', 'c4'])
    expect(fields.criteria?.[2]).toMatchObject({ text: 'New.', status: 'open', proof: [] })
    expect(marks.map((m) => [m.ref, m.kind])).toEqual([
      ['c3', 'removed'],
      ['c4', 'added'],
    ])
  })

  it('numbers plan steps from 1 after removals, adds at the end and marks removed steps by their old place', () => {
    const { fields, marks } = apply({
      plan: { change: [{ n: 3, text: 'Three, changed.' }], remove: [1], add: ['Four.'] },
    })
    expect(fields.plan?.steps).toEqual(['Two.', 'Three, changed.', 'Four.'])
    expect(marks.map((m) => [m.ref, m.kind])).toEqual([
      ['plan-removed-1', 'removed'],
      ['step2', 'changed'],
      ['step3', 'added'],
    ])
    expect(changesOf(marks)).toEqual(['Removed: Plan step 1', 'Changed: Plan step 2', 'Added: Plan step 3'])
  })

  it('changes the goal and the risk, and leaves untouched parts out of the fields', () => {
    const risk = { door: 'one-way' as const, areas: ['export'], rollback: 'restore' }
    const { fields, marks } = apply({ goal: 'A new goal.', risk })
    expect(Object.keys(fields).sort()).toEqual(['goal', 'risk'])
    expect(marks.map((m) => m.part)).toEqual(['goal', 'risk'])
  })

  it('marks a new mockup and hands back its HTML', () => {
    const html = '<!doctype html><html></html>'
    const applied = apply({ mockup: html })
    expect(applied.mockup).toBe(html)
    expect(changesOf(applied.marks)).toEqual(['Changed: Mockup'])
    expect(refsOf(applied.marks)).toEqual(['mockups'])
  })

  it('does nothing for an empty patch or a goal that did not change', () => {
    expect(apply({})).toEqual({ fields: {}, marks: [], mockup: null })
    expect(apply({ goal: record().goal }).marks).toEqual([])
  })

  it('refuses to touch a criterion or a plan step that does not exist', () => {
    expect(() => apply({ criteria: { remove: ['c9'] } })).toThrow(PatchRefused)
    expect(() => apply({ criteria: { change: [{ id: 'c9', text: 'x' }] } })).toThrow(PatchRefused)
    expect(() => apply({ plan: { remove: [5] } })).toThrow(PatchRefused)
    expect(() => apply({ outOfScope: { change: [{ n: 3, text: 'x' }] } })).toThrow(PatchRefused)
  })

  it('labels refs the way the chips do', () => {
    expect(['c2', 'step3', 'risk', 'pin1', 'mockups', 'out'].map(refLabel)).toEqual([
      'C2',
      'Plan step 3',
      'Risk',
      'Mockup, pin 1',
      'Mockup',
      'Out of scope',
    ])
    expect(displayRef('plan', 'plan-removed-4')).toBe('step4')
    expect(displayRef('out', 'out-removed-1')).toBe('out')
    expect(displayRef('criteria', 'c3')).toBe('c3')
  })
})
