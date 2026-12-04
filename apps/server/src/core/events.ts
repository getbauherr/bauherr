import { z } from 'zod'
import { markSchema } from './refine/patch'
import { refSchema } from './refine/refs'

export const STAGES = ['intake', 'brief', 'build', 'verify', 'ship', 'done'] as const
export const ACTORS = ['owner', 'factory', 'agent', 'reporter'] as const

export const stageSchema = z.enum(STAGES)
export type Stage = z.infer<typeof stageSchema>
export type Actor = (typeof ACTORS)[number]

const id = z.string().trim().min(1)

export const SUGGESTED_CHOICES = ['drop-criteria', 'accept-anyway', 'back-to-brief'] as const
export const suggestionSchema = z.object({
  choice: z.enum(SUGGESTED_CHOICES),
  criteria: z.array(id).min(1).optional(),
})
export type Suggestion = z.infer<typeof suggestionSchema>
const none = z.object({})
const run = { stage: stageSchema, runId: id }

const event = <T extends string, D extends z.ZodType>(type: T, data: D) =>
  z.object({ type: z.literal(type), data })

export const WRITE_KINDS = [
  'stage-label',
  'status-comment',
  'question',
  'merge',
  'close',
  'pull-request',
  'review',
  'reopen',
  'relation-add',
  'relation-remove',
  'comment',
  'update-branch',
] as const
const target = z.object({ repo: id, number: z.number().int().positive() })
const write = { kind: z.enum(WRITE_KINDS), target }

const held = z.boolean().optional()

const refineFrom = z.object({
  kind: z.enum(['answer', 'own', 'pin']),
  text: z.string().trim().min(1),
  decisionId: id.optional(),
  ref: refSchema.optional(),
  pin: z
    .object({
      n: z.number().int().positive(),
      attachment: z.number().int().positive(),
      x: z.number().min(0).max(100),
      y: z.number().min(0).max(100),
    })
    .optional(),
})

export type RefineFrom = z.infer<typeof refineFrom>

export const REFINE_STATUSES = ['ask', 'done', 'rewrite'] as const

export const deferredSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('question'), target, body: id, held }),
  z.object({ kind: z.literal('close'), target, reason: z.enum(['completed', 'not_planned', 'duplicate']), held }),
  z.object({ kind: z.literal('review'), target, body: id, held }),
  z.object({ kind: z.literal('status-comment'), target, held }),
  z.object({ kind: z.literal('reopen'), target, held }),
])
export type Deferred = z.infer<typeof deferredSchema>

export const autoAcceptedSchema = z.object({
  door: z.literal('two-way'),
  criteriaMet: z.number().int().min(1),
  criteriaTotal: z.number().int().min(1),
  checks: z.literal('passed'),
  sendBackPercent: z.number().min(0).max(100),
  maxSendBackPercent: z.number().min(0).max(100),
})
export type AutoAccepted = z.infer<typeof autoAcceptedSchema>

const eventSchema = z.discriminatedUnion('type', [
  event('intake.accepted', none),
  event('intake.asked', z.object({ round: z.number().int().positive() })),
  event('reporter.replied', none),
  event('reporter.reminded', none),
  event('reporter.silent', none),
  event('intake.closed', z.object({ reason: z.enum(['duplicate', 'not-planned', 'not-a-bug', 'answered']) })),
  event('intake.disputed', none),
  event('run.started', z.object({ ...run, fingerprint: id })),
  event('run.failed', z.object({ ...run, reason: id })),
  event('run.released', z.object(run)),
  event('run.expired', z.object({ ...run, reason: id })),
  event('brief.submitted', z.object({ runId: id })),
  event('brief.approved', z.object({ by: z.enum(['owner', 'rule']) })),
  event('brief.changes-requested', z.object({ note: id })),
  event('brief.discarded', none),
  event(
    'brief.refined',
    z.object({
      from: refineFrom,
      reply: z.string().min(1),
      status: z.enum(REFINE_STATUSES),
      topics: z.array(z.string()),
      refs: z.array(refSchema),
      marks: z.array(markSchema),
      changes: z.array(z.string()),
      asked: id.optional(),
      mockup: z.number().int().positive().optional(),
    }),
  ),
  event('brief.refine-failed', z.object({ from: refineFrom, reason: id, unreachable: z.boolean().optional() })),
  event('build.submitted', z.object({ runId: id, patchId: id, headSha: id, pr: z.number().int().positive() })),
  event('build.already-done', z.object({ runId: id, by: id, evidence: id })),
  event('ticket.done-elsewhere', none),
  event('pull.adopted', z.object({ pr: z.number().int().positive(), headSha: id, patchId: id })),
  event('pull.conflicted', z.object({ patchId: id, base: id })),
  event('pull.updated', z.object({ patchId: id, headSha: id })),
  event('checks.finished', z.object({ patchId: id, passed: z.boolean() })),
  event('review.submitted', z.object({ runId: id, patchId: id, headSha: id, findings: z.number().int().min(0) })),
  event('verify.passed', z.object({ runId: id, patchId: id, headSha: id })),
  event('verify.changes', z.object({ runId: id, patchId: id })),
  event('ship.merged', z.object({ sha: id })),
  event('ship.deployed', none),
  event('ship.deploy-stalled', z.object({ reason: z.enum(['failed', 'overdue']), checks: z.array(id) })),
  event('result.accepted', z.object({ auto: autoAcceptedSchema.optional() })),
  event('result.sent-back', z.object({ note: id })),
  event('production.approved', none),
  event('production.held', none),
  event('owner.note', z.object({ note: id })),
  event(
    'request.commented',
    z.object({
      messageId: z.number().int().positive(),
      author: id,
      role: z.enum(['product-owner', 'bauherr']),
      text: z.string(),
      files: z.number().int().min(0),
    }),
  ),
  event(
    'run.comments.delivered',
    z.object({ runId: id, through: z.number().int().positive(), count: z.number().int().positive() }),
  ),
  event(
    'ticket.closed',
    z.object({ reason: z.enum(['discarded', 'closed-on-forge', 'archived']), note: z.string().min(1).optional() }),
  ),
  event('ticket.restored', none),
  event('ticket.blocked', z.object({ reason: z.string().min(1).nullable() })),
  event('criteria.dropped', z.object({ criteria: z.array(id).min(1), note: z.string() })),
  event('verify.overridden', z.object({ patchId: id, headSha: id })),
  event(
    'question.asked',
    z.object({
      reason: id,
      options: z.array(id).min(2).max(4),
      text: z.string().trim().min(1).max(200).optional(),
      suggestion: suggestionSchema.optional(),
    }),
  ),
  event('question.answered', z.object({ option: id })),
  event('forge.write.started', z.object(write)),
  event('forge.write.done', z.object(write)),
  event('forge.write.failed', z.object({ ...write, reason: id })),
  event('forge.write.deferred', deferredSchema),
])

export type AppEvent = z.infer<typeof eventSchema>
export type EventType = AppEvent['type']
export type EventOf<T extends EventType> = Extract<AppEvent, { type: T }>

export const parseEvent = (stored: { type: string; data: unknown }): AppEvent =>
  eventSchema.parse({ type: stored.type, data: stored.data })
