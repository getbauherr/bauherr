import type { Decision } from '@/core/retro/schema'
import { api } from '../client'
import { navigateTo, revalidate } from '../navigate'
import type { OutcomeDecideRequest, OutcomeEditRequest, ProposalRef, TextRequest } from '../types/requests'
import type { ActionResult, OutcomeResult, StartRetroResult } from '../types/results'

export type { ActionResult, OutcomeResult }

const FIELDS = ['product', 'range', 'tag', 'from', 'to', 'since']

const here = (id: number) => `/memory/retro/${id}`

const change = async (retro: number, path: string, body?: unknown): Promise<ActionResult> => {
  const result = await api.post<ActionResult>(`/api/retros/${retro}/${path}`, body)
  if (!result.error) await revalidate()
  return result
}

export async function startRetroAction(form: FormData): Promise<void> {
  const params = Object.fromEntries(FIELDS.map((key) => [key, String(form.get(key) ?? '')]))
  const { id, error } = await api.post<StartRetroResult>('/api/retros', params)
  if (id !== undefined) return navigateTo(here(id))
  if (error === undefined) return navigateTo('/memory/retro')
  return navigateTo(`/memory/retro?${new URLSearchParams({ ...params, error }).toString()}`)
}

export async function prepareOpeningAction(retro: number): Promise<ActionResult> {
  return change(retro, 'opening')
}

export async function sendMessageAction(retro: number, text: string): Promise<ActionResult> {
  const body: TextRequest = { text }
  return change(retro, 'messages', body)
}

export async function acceptProposalAction(retro: number, id: string): Promise<ActionResult> {
  const body: ProposalRef = { id }
  return change(retro, 'accept', body)
}

export async function toOutcomeAction(retro: number): Promise<void> {
  const { error } = await api.post<ActionResult>(`/api/retros/${retro}/outcome`)
  if (error) throw new Error(error)
  await navigateTo(`${here(retro)}/outcome`)
}

export const decideChangeAction = async (retro: number, id: string, value: Decision): Promise<OutcomeResult> => {
  const body: OutcomeDecideRequest = { id, value }
  return api.post(`/api/retros/${retro}/outcome/changes/decide`, body)
}

export const editChangeAction = async (retro: number, id: string, add: string): Promise<OutcomeResult> => {
  const body: OutcomeEditRequest = { id, add }
  return api.post(`/api/retros/${retro}/outcome/changes/edit`, body)
}

export const decideTicketAction = async (retro: number, id: string, value: Decision): Promise<OutcomeResult> => {
  const body: OutcomeDecideRequest = { id, value }
  return api.post(`/api/retros/${retro}/outcome/tickets/decide`, body)
}

export const applyRetroAction = async (retro: number): Promise<OutcomeResult> => {
  const result = await api.post<OutcomeResult>(`/api/retros/${retro}/apply`)
  await revalidate()
  return result
}
