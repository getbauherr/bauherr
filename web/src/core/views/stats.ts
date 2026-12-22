import { type Stage } from '../events'
import { type Totals } from './totals'
import { STATES } from './status'

export type LiveRunView = {
  recordId: number
  number: number
  role: 'builder' | 'reviewer' | 'verifier'
  leasedBy: string | null
  status: 'queued' | 'claimed'
}

export type StageStat = {
  stage: Stage
  counts: Record<(typeof STATES)[number], number>
  total: number
  medianSeconds: number | null
  runs: LiveRunView[]
}

export type Stats = { stages: StageStat[]; totals: Totals }
