export type CommentRole = 'product-owner' | 'bauherr'

export type CommentFileView = { id: number; conversationId: number; name: string; contentType: string }

export type RequestComment = {
  id: number
  at: string
  author: string
  role: CommentRole
  text: string
  files: CommentFileView[]
}
