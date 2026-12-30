import { z } from 'zod'
import type { ConversationEntry } from '../conversation/conversation-api'
import type { RequestState } from '@/api/types/pages'
import type { RequestAction } from '@/api/types/requests'

const failure = z.object({ error: z.string() })
const state = z.object({ messages: z.custom<ConversationEntry[]>(), draft: z.custom<RequestState['draft']>() })

export type { RequestAction, RequestState }

const parsed = async <T extends z.ZodType>(res: Response, schema: T): Promise<z.infer<T>> => {
  const body: unknown = await res.json().catch(() => null)
  const refused = failure.safeParse(body).data?.error ?? `The factory refused the request (${res.status}).`
  if (!res.ok) throw new Error(refused)
  return schema.parse(body)
}

const json = (body: unknown): RequestInit => ({
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify(body),
})

export const requestApi = () => ({
  create: async (workspace: number, product: number): Promise<number> =>
    (await parsed(await fetch('/api/requests', json({ workspace, product })), z.object({ id: z.number() }))).id,
  state: async (id: number): Promise<RequestState> => parsed(await fetch(`/api/requests/${id}`), state),
  act: async (id: number, body: RequestAction): Promise<RequestState> =>
    parsed(await fetch(`/api/requests/${id}`, json(body)), state),
})

export type RequestApi = ReturnType<typeof requestApi>
