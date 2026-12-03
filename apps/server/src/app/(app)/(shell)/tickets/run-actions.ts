'use server'
import { revalidatePath } from 'next/cache'
import { notFound } from 'next/navigation'
import { z } from 'zod'
import { mayDecide, DecisionError } from '../../../../core/decide'
import { MESSAGE_TEXT_MAX } from '../../../../core/conversations/limits'
import { CommentRefused, requestConversation } from '../../../../core/requests/comments'
import { commentOnRequest } from '../../../../core/requests/issue-comment'
import { RecordNotFound } from '../../../../core/record/errors'
import { readRecord } from '../../../../core/record/store'
import { NothingToStop, restartRun, stopRun } from '../../../../core/stop'
import { engineDeps } from '../../../../jobs/engine-deps'
import { personOf } from '../../../../lib/person'
import { publicUrl } from '../../../../lib/oidc'
import { secret } from '../../../../lib/secrets'
import { currentWorkspace, payloadClient } from '../../lib/session'

const recordId = z.number().int().positive()
const steer = z.object({ recordId, text: z.string().trim().min(1).max(MESSAGE_TEXT_MAX) })

export type RunActionResult = { error?: string }

const allowed = async (id: number) => {
  const { user, workspace } = await currentWorkspace()
  if (!workspace) return notFound()
  const payload = await payloadClient()
  const stored = await readRecord(payload, id).catch((error: unknown) => {
    if (error instanceof RecordNotFound) return null
    throw error
  })
  const person = { id: String(user.id), role: user.role, workspaceIds: [workspace.id], name: personOf(user) }
  if (!stored || stored.workspace !== workspace.id || !mayDecide(person, workspace.id)) return notFound()
  return { payload, workspace: workspace.id, person }
}

export async function steerRun(raw: unknown): Promise<RunActionResult> {
  const parsed = steer.safeParse(raw)
  if (!parsed.success) return notFound()
  const { payload, workspace, person } = await allowed(parsed.data.recordId)
  const conversationId = await requestConversation(payload, workspace, parsed.data.recordId)
  const comment = {
    recordId: parsed.data.recordId,
    conversationId,
    text: parsed.data.text,
    fileIds: [],
    workspace,
    author: person.name,
    role: 'bauherr' as const,
    actorId: person.id,
  }
  try {
    const deps = { payload, forge: engineDeps(payload).forge, origin: publicUrl(), key: secret('PAYLOAD_SECRET') }
    await commentOnRequest(deps, comment)
  } catch (error) {
    if (error instanceof CommentRefused) return { error: error.message }
    throw error
  }
  revalidatePath(`/tickets/${comment.recordId}`)
  return {}
}

export async function stopTicketRun(raw: unknown): Promise<RunActionResult> {
  const id = recordId.safeParse(raw)
  if (!id.success) return notFound()
  const { payload, person } = await allowed(id.data)
  try {
    await stopRun(id.data, person, engineDeps(payload))
  } catch (error) {
    if (error instanceof NothingToStop || error instanceof DecisionError) return { error: error.message }
    throw error
  }
  revalidatePath(`/tickets/${id.data}`)
  return {}
}

export async function restartTicketRun(raw: unknown): Promise<RunActionResult> {
  const id = recordId.safeParse(raw)
  if (!id.success) return notFound()
  const { payload, person } = await allowed(id.data)
  try {
    await restartRun(id.data, person, engineDeps(payload))
  } catch (error) {
    if (error instanceof NothingToStop || error instanceof DecisionError) return { error: error.message }
    throw error
  }
  revalidatePath('/')
  revalidatePath(`/tickets/${id.data}`)
  return {}
}
