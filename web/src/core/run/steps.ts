import { z } from 'zod'
export type { StepKind } from '@/api/generated/StepKind'
export type { StepStatus } from '@/api/generated/StepStatus'
import type { RunStep } from '@/api/generated/RunStep'

export type { RunStep }

export const STEP_KINDS = ['thinking', 'read', 'edit', 'command', 'test', 'error', 'question', 'steer', 'note'] as const

export const STEP_STATUSES = ['running', 'done', 'failed'] as const

export const STEP_OUTPUT_MAX = 4096

export const STEP_TEXT_MAX = 500

export const STEP_FILES_MAX = 20

const tail = (value: string): string => (value.length > STEP_OUTPUT_MAX ? value.slice(-STEP_OUTPUT_MAX) : value)

const fields = {
  text: z.string().trim().min(1).max(STEP_TEXT_MAX),
  kind: z.enum(STEP_KINDS),
  planStep: z.number().int().min(1).max(99).optional(),
  output: z.string().transform(tail).optional(),
  status: z.enum(STEP_STATUSES).optional(),
  files: z.array(z.string().trim().min(1).max(200)).max(STEP_FILES_MAX).optional(),
}

export const storedStepSchema = z.object({
  at: z.string(),
  text: z.string(),
  kind: fields.kind.optional(),
  planStep: fields.planStep,
  output: z.string().optional(),
  status: fields.status,
  files: z.array(z.string()).optional(),
})

export const CHECK_STATUSES = ['met', 'open'] as const

export const criteriaChecksSchema = z.record(z.string(), z.enum(CHECK_STATUSES))

export type CriteriaChecks = z.infer<typeof criteriaChecksSchema>

export const planProgress = (
  plan: string[],
  steps: RunStep[],
  finished: boolean,
): { text: string; state: 'done' | 'current' | 'open' }[] => {
  const reached = steps.reduce((top, step) => Math.max(top, step.planStep ?? 0), 0)
  return plan.map((text, index) => {
    const number = index + 1
    if (finished || number < reached) return { text, state: 'done' }
    return { text, state: number === reached ? 'current' : 'open' }
  })
}
