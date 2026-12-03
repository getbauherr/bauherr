import { z } from 'zod'
import { HTML_MAX_BYTES } from '../attachments/image'
import { criterionSchema, riskSchema, type Criterion, type TicketRecord } from '../record/schema'
import { displayRef, refLabel, stepRef, type RefPart } from './refs'

const line = z.string().trim().min(1).max(160)
const position = z.number().int().min(1).max(7)
const criterionId = z.string().regex(/^c[1-9][0-9]*$/)
const HTML_START = /^\s*(<!doctype html|<html)[\s>]/i

const listPatch = z.object({
  add: z.array(line).max(3).optional(),
  change: z.array(z.object({ n: position, text: line })).max(7).optional(),
  remove: z.array(position).max(7).optional(),
})

const newCriterion = z.object({ text: line, verify: criterionSchema.shape.verify })

const criteriaPatch = z.object({
  add: z.array(newCriterion).max(3).optional(),
  change: z
    .array(z.object({ id: criterionId, text: line.optional(), verify: criterionSchema.shape.verify.optional() }))
    .max(7)
    .optional(),
  remove: z.array(criterionId).max(7).optional(),
})

export const briefPatchSchema = z.object({
  goal: z.string().trim().min(1).max(300).optional(),
  risk: riskSchema.optional(),
  criteria: criteriaPatch.optional(),
  plan: listPatch.optional(),
  outOfScope: listPatch.optional(),
  mockup: z
    .string()
    .max(HTML_MAX_BYTES)
    .refine((html) => HTML_START.test(html), 'must be a complete HTML page')
    .optional(),
})

export type BriefPatch = z.infer<typeof briefPatchSchema>

export const MARK_KINDS = ['changed', 'added', 'removed'] as const

export const markSchema = z.object({
  part: z.enum(['goal', 'mockups', 'flow', 'criteria', 'plan', 'risk', 'out']),
  ref: z.string().min(1),
  kind: z.enum(MARK_KINDS),
  old: z.string().optional(),
})

export type Mark = z.infer<typeof markSchema>

export class PatchRefused extends Error {
  constructor(message: string) {
    super(message)
    this.name = new.target.name
  }
}

export type Applied = { fields: Partial<TicketRecord>; marks: Mark[]; mockup: string | null }

const mark = (part: RefPart, ref: string, kind: Mark['kind'], old?: string): Mark => ({
  part,
  ref,
  kind,
  ...(old === undefined ? {} : { old }),
})

const nextCriterionId = (criteria: Criterion[]): string =>
  `c${Math.max(0, ...criteria.map((criterion) => Number(criterion.id.slice(1)))) + 1}`

const known = (criteria: Criterion[], id: string): Criterion => {
  const found = criteria.find((criterion) => criterion.id === id)
  if (!found) throw new PatchRefused(`${id} is not a criterion of this Brief: name an existing criterion.`)
  return found
}

const criteriaOf = (current: Criterion[], patch: NonNullable<BriefPatch['criteria']>) => {
  const marks: Mark[] = []
  let next = current.map((criterion) => {
    const change = patch.change?.find((candidate) => candidate.id === criterion.id)
    if (!change) return criterion
    marks.push(mark('criteria', criterion.id, 'changed', criterion.text))
    return { ...criterion, text: change.text ?? criterion.text, verify: change.verify ?? criterion.verify }
  })
  for (const { id } of patch.change ?? []) known(current, id)
  for (const id of patch.remove ?? []) marks.push(mark('criteria', id, 'removed', known(current, id).text))
  next = next.filter((criterion) => !(patch.remove ?? []).includes(criterion.id))
  for (const { text, verify } of patch.add ?? []) {
    const id = nextCriterionId([...current, ...next])
    next = [...next, { id, text, verify, status: 'open', proof: [] }]
    marks.push(mark('criteria', id, 'added'))
  }
  return { next, marks }
}

type Items = { next: string[]; marks: Mark[] }

const itemsOf = (current: string[], patch: z.infer<typeof listPatch>, part: 'plan' | 'out'): Items => {
  const removed = new Set(patch.remove ?? [])
  for (const n of [...removed, ...(patch.change ?? []).map((entry) => entry.n)]) {
    if (n > current.length) throw new PatchRefused(`Item ${n} of ${part} does not exist: name an existing item.`)
  }
  const marks: Mark[] = []
  const kept: string[] = []
  current.forEach((text, index) => {
    const n = index + 1
    if (removed.has(n)) return void marks.push(mark(part, `${part}-removed-${n}`, 'removed', text))
    const change = patch.change?.find((entry) => entry.n === n)
    kept.push(change?.text ?? text)
    if (change) marks.push(mark(part, part === 'plan' ? stepRef(kept.length) : 'out', 'changed', text))
  })
  const added = patch.add ?? []
  added.forEach((_, index) => {
    const ref = part === 'plan' ? stepRef(kept.length + index + 1) : 'out'
    marks.push(mark(part, ref, 'added'))
  })
  return { next: [...kept, ...added], marks }
}

const withCriteria = (applied: Applied, record: TicketRecord, patch: BriefPatch): Applied => {
  if (!patch.criteria) return applied
  const { next, marks } = criteriaOf(record.criteria, patch.criteria)
  return { ...applied, fields: { ...applied.fields, criteria: next }, marks: [...applied.marks, ...marks] }
}

const withPlan = (applied: Applied, record: TicketRecord, patch: BriefPatch): Applied => {
  if (!patch.plan) return applied
  const { next, marks } = itemsOf(record.plan.steps, patch.plan, 'plan')
  return { ...applied, fields: { ...applied.fields, plan: { steps: next } }, marks: [...applied.marks, ...marks] }
}

const withOut = (applied: Applied, record: TicketRecord, patch: BriefPatch): Applied => {
  if (!patch.outOfScope) return applied
  const { next, marks } = itemsOf(record.outOfScope, patch.outOfScope, 'out')
  return { ...applied, fields: { ...applied.fields, outOfScope: next }, marks: [...applied.marks, ...marks] }
}

const withRisk = (applied: Applied, record: TicketRecord, patch: BriefPatch): Applied =>
  patch.risk
    ? {
        ...applied,
        fields: { ...applied.fields, risk: patch.risk },
        marks: [...applied.marks, mark('risk', 'risk', 'changed', record.risk?.rollback)],
      }
    : applied

const withGoal = (applied: Applied, record: TicketRecord, patch: BriefPatch): Applied =>
  patch.goal === undefined || patch.goal === record.goal
    ? applied
    : {
        ...applied,
        fields: { ...applied.fields, goal: patch.goal },
        marks: [...applied.marks, mark('goal', 'goal', 'changed', record.goal)],
      }

export const applyBriefPatch = (record: TicketRecord, patch: BriefPatch): Applied => {
  const start: Applied = { fields: {}, marks: [], mockup: patch.mockup ?? null }
  const applied = [withGoal, withCriteria, withPlan, withOut, withRisk].reduce(
    (now, step) => step(now, record, patch),
    start,
  )
  return applied.mockup === null
    ? applied
    : { ...applied, marks: [...applied.marks, mark('mockups', 'mockups', 'changed')] }
}

export const changesOf = (marks: Mark[]): string[] =>
  marks.map((entry) => {
    const verb = { changed: 'Changed', added: 'Added', removed: 'Removed' }[entry.kind]
    return `${verb}: ${refLabel(displayRef(entry.part, entry.ref))}`
  })

export const refsOf = (marks: Mark[]): string[] => [
  ...new Set(marks.filter((entry) => entry.kind !== 'removed').map((entry) => entry.ref)),
]
