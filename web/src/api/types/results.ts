import type { StoredFile } from '@/core/conversations/store'
import type { Outcome } from '@/core/retro/schema'
import type { DecideIntent } from '@/core/steer/intent'
import type { SteerOutcome } from '@/core/steer/turn'
import type { ChangeTable } from '@/lib/change-tables'

export type { DecideIntent, SteerOutcome, StoredFile }

export type ApiErrorBody = { error: string }

export type ActionResult = { error?: string }

export type FormState = {
  saved?: boolean
  error?: string
  fields?: Record<string, string>
  notice?: string
  redirect?: string
}

export type RefineResult = { error?: string; failed?: boolean }

export type SteerResult = { error?: string; outcome?: SteerOutcome }

export type OutcomeResult = { outcome?: Outcome; error?: string }

export type StartRetroResult = { id?: number; error?: string }

export type MoveCardResult = { moved: boolean }

export type IdResult = { id: number }

export type UploadReceipt = { attachmentId: number; proofId: number | null }

export type AlertResult = { opened: number; commented: number; ignored: number }

export type ChangesView = { v: number; stamps: Partial<Record<ChangeTable, number | null>> }

export type HealthBody = { ok: boolean; version: string; commit: string; startedAt: string; stale?: string[] }

export type RepositoryNames = string[] | null
