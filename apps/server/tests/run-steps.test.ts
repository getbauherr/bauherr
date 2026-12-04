import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'bun:test'
import {
  checksOf,
  criteriaChecksInputSchema,
  planProgress,
  STEP_OUTPUT_MAX,
  stepInputSchema,
  stepOf,
  storedStepSchema,
  kindOf,
} from '../src/core/run/steps'

describe('heartbeat step schema', () => {
  it('accepts a plain sentence as a note', () => {
    const step = stepOf(stepInputSchema.parse('reading the plan'), new Date('2026-12-03T10:00:00Z'))
    expect(step).toEqual({ at: '2026-12-03T10:00:00.000Z', text: 'reading the plan' })
    expect(kindOf(step)).toBe('note')
  })

  it('accepts a typed step and defaults the kind to note', () => {
    const typed = stepInputSchema.parse({ text: 'bun test', kind: 'command', planStep: 2, files: ['a.ts'] })
    expect(typed).toMatchObject({ kind: 'command', planStep: 2, files: ['a.ts'] })
    expect(stepInputSchema.parse({ text: 'hm' })).toMatchObject({ kind: 'note' })
  })

  it('keeps the last 4 KB of an output', () => {
    const output = `${'x'.repeat(STEP_OUTPUT_MAX)}END`
    const parsed = stepInputSchema.parse({ text: 't', kind: 'test', output })
    expect(typeof parsed === 'object' && parsed.output?.length).toBe(STEP_OUTPUT_MAX)
    expect(typeof parsed === 'object' && parsed.output?.endsWith('END')).toBe(true)
  })

  it('refuses an unknown kind, an unknown field and a bad plan step', () => {
    expect(stepInputSchema.safeParse({ text: 't', kind: 'dance' }).success).toBe(false)
    expect(stepInputSchema.safeParse({ text: 't', other: 1 }).success).toBe(false)
    expect(stepInputSchema.safeParse({ text: 't', planStep: 0 }).success).toBe(false)
  })

  it('still reads steps stored before kinds existed', () => {
    expect(storedStepSchema.parse({ at: '2026-12-03T10:00:00Z', text: 'old' })).toEqual({
      at: '2026-12-03T10:00:00Z',
      text: 'old',
    })
  })
})

describe('criteria self-checks and plan progress', () => {
  it('turns the heartbeat list into a map and refuses other statuses', () => {
    const given = criteriaChecksInputSchema.parse([
      { id: 'c1', status: 'met' },
      { id: 'c2', status: 'open' },
    ])
    expect(checksOf(given)).toEqual({ c1: 'met', c2: 'open' })
    expect(criteriaChecksInputSchema.safeParse([{ id: 'c1', status: 'partial' }]).success).toBe(false)
  })

  it('counts plan steps before the reported one as done', () => {
    const steps = [{ at: 'a', text: 't', planStep: 3 }]
    expect(planProgress(['a', 'b', 'c', 'd'], steps, false).map((p) => p.state)).toEqual([
      'done',
      'done',
      'current',
      'open',
    ])
    expect(planProgress(['a', 'b'], steps, true).map((p) => p.state)).toEqual(['done', 'done'])
  })
})

describe('the pack tells agents to report typed steps', () => {
  const read = (name: string) =>
    readFileSync(join(__dirname, '..', '..', '..', 'pack', name), 'utf8').replace(/\s+/g, ' ')

  it('the Build skill names the step fields and the criteria checks', () => {
    const skill = read('skills/build.md')
    expect(skill).toMatch(/step: \{text, kind, planStep, output, status, files\}/)
    expect(skill).toMatch(/`criteria` is `\[\{id, status\}\]`/)
    expect(skill).toMatch(/The verifier confirms it later/)
  })

  it('the Verify skill asks for typed steps', () => {
    expect(read('skills/verify.md')).toMatch(/typed step `\{text, kind, planStep\?, output\?, status\?, files\?\}`/)
  })
})
