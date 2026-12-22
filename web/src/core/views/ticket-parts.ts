import { type Stage } from '../events'
import { type RunStep, type StoredContext } from '../run/schema'
import { type CriteriaChecks } from '../run/steps'

export type RunView = {
  id: number
  stage: Stage
  role: string
  status: string
  leasedBy: string | null
  steps: RunStep[]
  error: string | null
  costUsd: number | null
  model: string | null
  criteriaChecks: CriteriaChecks
  context: StoredContext | null
  startedAt: string | null
  finishedAt: string | null
  beatAt: string
}

export type ProofView = {
  id: number
  kind: string
  source: string
  sha: string
  body: string | null
  url: string | null
  attachment: { id: number; caption: string } | null
}

export type ProofGroup = { criterion: string; proofs: ProofView[] }

export type CheckView = { name: string; status: string; conclusion: string | null; url: string }

export type OtherPull = { number: number; title: string; url: string; author: string; state: 'open' | 'draft' }
