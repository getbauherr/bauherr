import { createElement, type ReactNode } from 'react'
import { RequestRow } from '@/components/request/RequestRows'
import type { RequestCursor } from '@/core/views/request-list'
import { api } from '../client'
import { navigateTo, revalidate } from '../navigate'
import type { RequestsMore } from '../types/pages'
import type { ChooseProductRequest, CommentRequest, RequestsMoreQuery } from '../types/requests'
import type { ActionResult, IdResult } from '../types/results'

export type CommentResult = ActionResult

export async function startRequestConversation(recordId: number): Promise<number> {
  return (await api.post<IdResult>(`/api/requests/records/${recordId}/conversation`)).id
}

export async function commentOnRequestAction(raw: CommentRequest & { recordId: number }): Promise<CommentResult> {
  const { recordId, ...comment } = raw
  const result = await api.post<CommentResult>(`/api/requests/records/${recordId}/comments`, comment)
  if (!result.error) await revalidate()
  return result
}

export async function chooseRequestProduct(product: number): Promise<void> {
  const body: ChooseProductRequest = { product }
  await api.post('/api/requests/product', body)
  await navigateTo(`/requests?product=${product}`)
}

export async function moreRequests(
  request: RequestsMoreQuery & { staff: boolean },
): Promise<{ rows: ReactNode[]; cursor: RequestCursor | null }> {
  const { staff, cursor, ...query } = request
  const more = await api.get<RequestsMore>('/api/requests/more', { ...query, cursor: JSON.stringify(cursor) })
  return {
    rows: more.list.map((item) => createElement(RequestRow, { key: item.row.recordId, item, staff })),
    cursor: more.cursor,
  }
}
