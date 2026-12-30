import { api } from '../client'
import { revalidate } from '../navigate'
import type { DocumentChoice, SaveDocumentRequest } from '../types/requests'
import type { ActionResult } from '../types/results'

export type { DocumentChoice }
export type DocumentResult = ActionResult

export async function saveDocumentAction(raw: SaveDocumentRequest): Promise<DocumentResult> {
  const result = await api.post<DocumentResult>('/api/memory/document', raw)
  if (!result.error) await revalidate()
  return result
}
