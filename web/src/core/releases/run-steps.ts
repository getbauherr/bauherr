import { z } from 'zod'

export const STEP_IDS = ['tag', 'deploy', 'wait', 'check', 'publish', 'tell'] as const

export const stepSchema = z.object({
  id: z.enum(STEP_IDS),
  status: z.enum(['todo', 'done', 'failed']),
  link: z.string().nullable(),
  detail: z.string().nullable(),
  at: z.string().nullable(),
  started: z.boolean().optional(),
})

export type Step = z.infer<typeof stepSchema>

export const ticketRefSchema = z.object({ recordId: z.number(), number: z.number() })

export type TicketRef = z.infer<typeof ticketRefSchema>

export const RUN_STATES = ['running', 'failed', 'done', 'abandoned'] as const

export type RunState = (typeof RUN_STATES)[number]

export type ReleaseRun = {
  id: number
  workspace: number
  product: number
  version: string
  sha: string
  state: RunState
  steps: Step[]
  body: string
  tickets: TicketRef[]
  forgeRelease: string | null
  failure: string | null
}

export const OPTIONS = ['check-again', 'release-fixed-later'] as const

export type RunOption = (typeof OPTIONS)[number]
