import { z } from 'zod'
import { REFINE_STATUSES } from '../events'
import { briefPatchSchema } from './patch'
import { refSchema } from './refs'

const text = (max: number) => z.string().trim().min(1).max(max)

const nextSchema = z.object({
  ref: refSchema,
  why: text(300),
  question: text(200),
  options: z.array(z.object({ label: text(80), detail: text(300).optional() })).min(2).max(4),
  recommended: z.number().int().min(1).max(4),
})

export type NextQuestion = z.infer<typeof nextSchema>

const outputSchema = z
  .object({
    reply: text(500),
    status: z.enum(REFINE_STATUSES),
    topics: z.array(text(60)).max(8).default([]),
    patch: briefPatchSchema.default({}),
    refs: z.array(refSchema).max(6).default([]),
    next: nextSchema.optional(),
  })
  .superRefine((out, ctx) => {
    if (out.status === 'ask' && out.next === undefined) {
      ctx.addIssue({ code: 'custom', path: ['next'], message: 'status ask needs the next question' })
    }
    if (out.status !== 'ask' && out.next !== undefined) {
      ctx.addIssue({ code: 'custom', path: ['next'], message: 'only status ask has a next question' })
    }
    if (out.next !== undefined && out.next.recommended > out.next.options.length) {
      ctx.addIssue({ code: 'custom', path: ['next', 'recommended'], message: 'must point at one of the options' })
    }
    if (out.status === 'rewrite' && Object.keys(out.patch).length > 0) {
      ctx.addIssue({ code: 'custom', path: ['patch'], message: 'a rewrite carries no patch' })
    }
  })

export type RefineOutput = z.infer<typeof outputSchema>

export class RefineOutputInvalid extends Error {
  constructor(message: string) {
    super(message)
    this.name = new.target.name
  }
}

export const parseRefine = (raw: string): RefineOutput => {
  const start = raw.indexOf('{')
  const end = raw.lastIndexOf('}')
  if (start < 0 || end < start) throw new RefineOutputInvalid('The model did not answer with a JSON object.')
  let json: unknown
  try {
    json = JSON.parse(raw.slice(start, end + 1))
  } catch {
    throw new RefineOutputInvalid('The model answer is not valid JSON.')
  }
  const parsed = outputSchema.safeParse(json)
  if (parsed.success) return parsed.data
  const issue = parsed.error.issues[0]
  const where = issue?.path.join('.') || '(root)'
  throw new RefineOutputInvalid(`The model answer is invalid at ${where}: ${issue?.message}`)
}
