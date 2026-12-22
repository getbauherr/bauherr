import type { Candidate } from '@/core/views/ticket-relations'
import { api } from '../client'
import { revalidate } from '../navigate'
import type {
  AnswerRequest,
  ArchiveRequest,
  CandidateQuery,
  DecideRequest,
  PinRequest,
  RelationRequest,
  RetryRequest,
  TextRequest,
} from '../types/requests'
import type { ActionResult, RefineResult } from '../types/results'

export type DecisionResult = ActionResult
export type ArchiveResult = ActionResult
export type RelationResult = ActionResult
export type RunActionResult = ActionResult
export type { RefineResult }

type Of<T> = T & { recordId: number }

export type DecideInput = Of<DecideRequest>

const change = async <T extends ActionResult>(recordId: number, path: string, body?: unknown): Promise<T> => {
  const result = await api.post<T>(`/api/tickets/${recordId}/${path}`, body)
  if (!result.error) await revalidate()
  return result
}

export async function decideTicket(raw: DecideInput | Record<string, unknown>): Promise<DecisionResult> {
  const { recordId, ...decision } = raw as DecideInput
  return change(recordId, 'decide', decision)
}

export async function archiveTicket({ recordId, ...body }: Of<ArchiveRequest>): Promise<ArchiveResult> {
  return change(recordId, 'archive', body)
}

export async function discardTicket({ recordId, ...body }: Of<ArchiveRequest>): Promise<ArchiveResult> {
  return change(recordId, 'discard', body)
}

export async function restoreTicket({ recordId, ...body }: Of<ArchiveRequest>): Promise<ArchiveResult> {
  return change(recordId, 'restore', body)
}

export async function answerBriefQuestion({ recordId, ...body }: Of<AnswerRequest>): Promise<RefineResult> {
  return change(recordId, 'refine/answer', body)
}

export async function commentOnMockup({ recordId, ...body }: Of<PinRequest>): Promise<RefineResult> {
  return change(recordId, 'refine/pin', body)
}

export async function retryRefinement({ recordId, ...body }: Of<RetryRequest>): Promise<RefineResult> {
  return change(recordId, 'refine/retry', body)
}

export async function addTicketRelation({ recordId, ...body }: Of<RelationRequest>): Promise<RelationResult> {
  return change(recordId, 'relations', body)
}

export async function removeTicketRelation({ recordId, ...body }: Of<RelationRequest>): Promise<RelationResult> {
  return change(recordId, 'relations/remove', body)
}

export async function searchRelationCandidates({ recordId, query }: Of<CandidateQuery>): Promise<Candidate[]> {
  return api.get(`/api/tickets/${recordId}/relations/candidates`, { query })
}

export async function steerRun({ recordId, ...body }: Of<TextRequest>): Promise<RunActionResult> {
  return change(recordId, 'run/steer', body)
}

export async function stopTicketRun(recordId: number): Promise<RunActionResult> {
  return change(recordId, 'run/stop')
}

export async function restartTicketRun(recordId: number): Promise<RunActionResult> {
  return change(recordId, 'run/restart')
}
