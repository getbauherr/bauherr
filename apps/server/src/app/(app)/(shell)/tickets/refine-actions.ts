'use server'
import { revalidatePath } from 'next/cache'
import { notFound } from 'next/navigation'
import { z } from 'zod'
import { decide, DecisionError, type Person } from '../../../../core/decide'
import type { RefineFrom } from '../../../../core/events'
import { answerDecision, answerInput, pinFrom, pinInput, retryFrom } from '../../../../core/refine/answer'
import { mirrorRefined } from '../../../../core/refine/mirror'
import { refineTurn } from '../../../../core/refine/turn'
import { RecordNotFound } from '../../../../core/record/errors'
import { readRecord } from '../../../../core/record/store'
import { engineDeps } from '../../../../jobs/engine-deps'
import { personOf } from '../../../../lib/person'
import { refineDeps } from '../../lib/refine-model'
import { currentWorkspace, payloadClient } from '../../lib/session'

export type RefineResult = { error?: string; failed?: boolean }

const retryInput = z.object({ recordId: z.number().int().positive(), failedId: z.number().int().positive() })

const REWRITE_PREFIX = 'The owner answered in a way that changes the ticket'

type Actor = { person: Person; workspace: number }

const rewrite = async (actor: Actor, recordId: number, note: string): Promise<void> => {
  const payload = await payloadClient()
  const { card } = await readRecord(payload, recordId)
  const decision = { ask: 'brief', choice: 'request-changes', seq: card?.seq ?? 0, note: `${REWRITE_PREFIX}: ${note}` }
  await decide(recordId, actor.person, decision, engineDeps(payload))
}

const turnFor = async (actor: Actor, recordId: number, from: RefineFrom): Promise<RefineResult> => {
  const payload = await payloadClient()
  const input = { workspace: actor.workspace, recordId, from }
  const outcome = await refineTurn(payload, await refineDeps(payload), input)
  if (outcome.kind === 'failed') return { failed: true }
  if (outcome.status === 'rewrite') await rewrite(actor, recordId, outcome.note)
  else await mirrorRefined(engineDeps(payload), recordId)
  return {}
}

const guarded = async (recordId: number, start: (person: Person) => Promise<RefineFrom>): Promise<RefineResult> => {
  const { user, workspace } = await currentWorkspace()
  if (!workspace) return notFound()
  const person = { id: String(user.id), role: user.role, workspaceIds: [workspace.id], name: personOf(user) }
  try {
    const result = await turnFor({ person, workspace: workspace.id }, recordId, await start(person))
    revalidatePath(`/tickets/${recordId}`)
    return result
  } catch (error) {
    if (error instanceof RecordNotFound) return notFound()
    if (!(error instanceof DecisionError)) throw error
    return { error: error.message }
  }
}

export async function answerBriefQuestion(raw: unknown): Promise<RefineResult> {
  const parsed = answerInput.safeParse(raw)
  if (!parsed.success) return notFound()
  const payload = await payloadClient()
  return guarded(parsed.data.recordId, (person) => answerDecision(payload, person, parsed.data, new Date()))
}

export async function commentOnMockup(raw: unknown): Promise<RefineResult> {
  const parsed = pinInput.safeParse(raw)
  if (!parsed.success) return notFound()
  const payload = await payloadClient()
  return guarded(parsed.data.recordId, (person) => pinFrom(payload, person, parsed.data))
}

export async function retryRefinement(raw: unknown): Promise<RefineResult> {
  const parsed = retryInput.safeParse(raw)
  if (!parsed.success) return notFound()
  const payload = await payloadClient()
  const { recordId, failedId } = parsed.data
  return guarded(recordId, (person) => retryFrom(payload, person, recordId, failedId))
}
