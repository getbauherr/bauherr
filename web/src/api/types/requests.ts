import type { Stage } from './shared'
import type { LaneCursor, RequestCursor, RequestFilter } from './views'
import type { RelationFilter } from '@/lib/board-relations'

export type { LoginRequest } from '@/api/generated/LoginRequest'
export type { SelectWorkspaceRequest } from '@/api/generated/SelectWorkspaceRequest'
export type { MoveCardRequest } from '@/api/generated/MoveCardRequest'
export type { DecideRequest } from '@/api/generated/DecideRequest'
export type { ArchiveRequest } from '@/api/generated/ArchiveRequest'
export type { RelationRequest } from '@/api/generated/RelationRequest'
export type { RelationGroup } from '@/api/generated/RelationGroup'
export type { TextRequest } from '@/api/generated/TextRequest'
export type { ChooseProductRequest } from '@/api/generated/ChooseProductRequest'
export type { CommentRequest } from '@/api/generated/CommentRequest'
export type { NewDraftRequest } from '@/api/generated/NewDraftRequest'
export type { RequestAction } from '@/api/generated/RequestAction'
export type { NewConversationRequest } from '@/api/generated/NewConversationRequest'
export type { NewMessageRequest } from '@/api/generated/NewMessageRequest'
export type { DocumentChoice } from '@/api/generated/DocumentChoice'
export type { SaveDocumentRequest } from '@/api/generated/SaveDocumentRequest'
export type { ProposalRef } from '@/api/generated/ProposalRef'
export type { OutcomeDecideRequest } from '@/api/generated/OutcomeDecideRequest'
export type { OutcomeEditRequest } from '@/api/generated/OutcomeEditRequest'
export type { NoteEditRequest } from '@/api/generated/NoteEditRequest'
export type { NoteAddRequest } from '@/api/generated/NoteAddRequest'
export type { NoteRef } from '@/api/generated/NoteRef'
export type { ReleaseStartRequest } from '@/api/generated/ReleaseStartRequest'
export type { ReleaseAnswerRequest } from '@/api/generated/ReleaseAnswerRequest'

export type AnswerRequest = { decisionId: string; option?: string; own?: string; ref?: string }

export type PinRequest = { attachment: number; x: number; y: number; text: string }

export type RetryRequest = { failedId: number }

export type CandidateQuery = { query: string }

export type LaneQuery = {
  stage: Exclude<Stage, 'done'>
  product?: number
  relation?: RelationFilter
  parent?: 'with' | 'without'
  limit?: number
  cursor: LaneCursor
}

export type RequestsMoreQuery = { product: number; show: RequestFilter; limit?: number; cursor: RequestCursor }
