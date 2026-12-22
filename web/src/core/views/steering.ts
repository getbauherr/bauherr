import type { CommentRole } from '../requests/comments'

export type SteerView = {
  id: number
  at: string
  author: string
  role: CommentRole
  text: string
  readAt: string | null
}
