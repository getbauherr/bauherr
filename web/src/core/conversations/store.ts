export type StoredFile = { id: number; name: string; contentType: string; bytes: number }

export type ConversationMessage = {
  id: number
  role: 'user' | 'assistant'
  text: string
  createdAt: string
  files: StoredFile[]
}

export type CommentFile = StoredFile & { conversationId: number }
