import type { Stage } from '../events'
import { type StepKind, type StepStatus } from '../run/steps'
import type { RunView } from './ticket-parts'

export type FeedStep = {
  kind: StepKind
  at: string
  text: string
  planStep: number | null
  output: string | null
  status: StepStatus
  files: string[]
  steer: { author: string; readAt: string | null } | null
}

export type FeedRun = {
  type: 'run'
  id: number
  stage: Stage
  role: string
  status: string
  round: number
  startedAt: string | null
  endedAt: string | null
  beatAt: string
  error: string | null
  steps: FeedStep[]
}

export type FeedEvent = { type: 'event'; id: number; stage: Stage; at: string; text: string }

export type FeedItem = FeedRun | FeedEvent

const LIVE = ['queued', 'claimed']

export const isLive = (run: Pick<RunView, 'status'>): boolean => LIVE.includes(run.status)

export const feedOfStage = (feed: FeedItem[], stage: Stage): FeedItem[] => feed.filter((item) => item.stage === stage)
