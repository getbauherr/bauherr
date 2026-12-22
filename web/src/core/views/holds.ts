import { type Stage } from '../events'

export type Hold =
  | { kind: 'product-observing'; product: number; name: string; waiting: number }
  | { kind: 'no-agent-connected'; role: string; queued: number; byStage: { stage: Stage; queued: number }[] }
  | { kind: 'runner-idle'; queued: number }
  | { kind: 'tickets-stuck'; tickets: { recordId: number; repo: string; number: number }[] }
  | { kind: 'sync-failed'; repo: string; error: string; at: string | null }
  | { kind: 'checks-not-started'; recordId: number; number: number; waitedMinutes: number }

export type NoAgentHold = Extract<Hold, { kind: 'no-agent-connected' }>
