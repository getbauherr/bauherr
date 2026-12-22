import type { Stage } from '@/core/events'
import type { DOCUMENT_SCOPES } from '@/core/memory'
import type { RunOption } from '@/core/releases/run-steps'
import type { Decision as RetroDecision } from '@/core/retro/schema'
import type { InboxCursor } from '@/core/views/inbox'
import type { LaneCursor } from '@/core/views/lanes'
import type { RequestCursor } from '@/core/views/request-list'
import type { RequestFilter } from '@/core/views/request-status'
import type { RelationGroup } from '@/core/views/ticket-relations'
import type { RelationFilter } from '@/lib/board-relations'
import type { ChangeTable } from '@/lib/change-tables'

export type LoginRequest = { email: string; password: string }

export type SelectWorkspaceRequest = { slug: string }

export type BoardQuery = { product?: string; relation?: string; group?: string }

export type LaneQuery = {
  stage: Exclude<Stage, 'done'>
  product?: number
  relation?: RelationFilter
  parent?: 'with' | 'without'
  limit?: number
  cursor: LaneCursor
}

export type PageQuery = { limit?: number; cursor: InboxCursor }

export type MoveCardRequest = { recordId: number; afterId: number | null }

export type DecideRequest = {
  ask: string
  choice: string
  seq: number
  note?: string
  answers?: Record<string, string>
  ownAnswers?: Record<string, string>
  dropRelations?: number[]
  criteria?: string[]
}

export type ArchiveRequest = { reason?: string }

export type AnswerRequest = { decisionId: string; option?: string; own?: string; ref?: string }

export type PinRequest = { attachment: number; x: number; y: number; text: string }

export type RetryRequest = { failedId: number }

export type RelationRequest = { group: RelationGroup; other: number }

export type CandidateQuery = { query: string }

export type TextRequest = { text: string }

export type RequestsQuery = { product?: string; show?: string }

export type RequestsMoreQuery = { product: number; show: RequestFilter; limit?: number; cursor: RequestCursor }

export type ChooseProductRequest = { product: number }

export type NewRequestQuery = { product?: string; draft?: string }

export type CommentRequest = { conversationId: number; text: string; fileIds: number[] }

export type NewDraftRequest = { workspace?: number; product: number }

export type RequestAction =
  | { action: 'message'; text: string; fileIds: number[] }
  | { action: 'type'; type: 'bug' | 'change' | 'question' | 'chore' }
  | { action: 'send' | 'join' | 'close' }

export type NewConversationRequest = { workspace?: number; title: string; recordId?: number }

export type NewMessageRequest = { text: string; fileIds: number[] }

export type InsightsQuery = { days?: string; product?: string }

export type MemoryQuery = { scope?: string; product?: string }

export type DocumentChoice = { scope: (typeof DOCUMENT_SCOPES)[number]; product?: number }

export type SaveDocumentRequest = DocumentChoice & { body: string }

export type RetroStartQuery = {
  product?: string
  range?: string
  tag?: string
  from?: string
  to?: string
  since?: string
}

export type StartRetroRequest = Required<RetroStartQuery>

export type ProposalRef = { id: string }

export type OutcomeDecideRequest = { id: string; value: RetroDecision }

export type OutcomeEditRequest = { id: string; add: string }

export type ReleasesQuery = { product?: string }

export type NoteEditRequest = { item: string; title: string; text: string; area: string }

export type NoteAddRequest = { kind: string; title: string; text: string; area: string }

export type NoteRef = { item: string }

export type ReleaseStartRequest = { version: string }

export type ReleaseAnswerRequest = { run: string; option: RunOption | string }

export type AuditQuery = { actor?: string }

export type ChangesQuery = { tables?: string }

export type AlertBody = { title: string; fingerprint: string }

export type ChangeTables = ChangeTable
