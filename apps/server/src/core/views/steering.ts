import type { StoredEvent } from '../record/store'
import type { CommentRole, RequestComment } from '../requests/comments'

export type SteerView = {
  id: number
  at: string
  author: string
  role: CommentRole
  text: string
  readAt: string | null
}

export const steeringOf = (comments: RequestComment[], events: StoredEvent[]): SteerView[] =>
  comments.map(({ id, at, author, role, text }) => ({
    id,
    at,
    author,
    role,
    text,
    readAt:
      events.find((event) => event.type === 'run.comments.delivered' && event.data.through >= id)?.createdAt ?? null,
  }))
