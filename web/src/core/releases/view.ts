import { type LastCheck } from '../readiness/last-check'
import { type MergedTicket } from './merged'
import { type StoredNotes } from './notes-store'
import { type ReleaseState } from './state'

export type PastVersion = {
  tag: string
  at: string | null
  changes: number
  notes: string | null
  url: string | null
}

export type ReleasesView = {
  products: { id: number; name: string }[]
  product: { id: number; name: string } | null
  production: { sha: string; tag: string | null; at: string | null; url: string | null } | null
  staging: ReleaseState['staging']
  ready: { since: string | null; tickets: MergedTicket[]; visible: number } | null
  past: PastVersion[]
  notes: StoredNotes | null
  check: LastCheck | null
}
