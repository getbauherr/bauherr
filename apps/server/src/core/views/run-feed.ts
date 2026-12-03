import type { Stage } from '../events'
import { kindOf, type RunStep, type StepKind, type StepStatus } from '../run/steps'
import type { EventView } from './activity'
import type { SteerView } from './steering'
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

const stepOf = (step: RunStep, last: boolean, claimed: boolean): FeedStep => ({
  kind: kindOf(step),
  at: step.at,
  text: step.text,
  planStep: step.planStep ?? null,
  output: step.output ?? null,
  status: step.status ?? (last && claimed ? 'running' : 'done'),
  files: step.files ?? [],
  steer: null,
})

const steerStep = (steer: SteerView): FeedStep => ({
  kind: 'steer',
  at: steer.at,
  text: steer.text,
  planStep: null,
  output: null,
  status: 'done',
  files: [],
  steer: { author: steer.author, readAt: steer.readAt },
})

const within = (at: string, run: RunView): boolean =>
  run.startedAt !== null && at >= run.startedAt && (run.finishedAt === null || at <= run.finishedAt)

const stepsOf = (run: RunView, steers: SteerView[]): FeedStep[] => {
  const claimed = run.status === 'claimed'
  const reported = run.steps.map((step, index) => stepOf(step, index === run.steps.length - 1, claimed))
  const sent = steers.filter((steer) => within(steer.at, run)).map(steerStep)
  return [...reported, ...sent].sort((a, b) => a.at.localeCompare(b.at))
}

const roundsOf = (runs: RunView[]): number[] =>
  runs.map((run, index) => runs.slice(0, index + 1).filter((r) => r.stage === run.stage && r.role === run.role).length)

const NOISE = ['request.commented', 'run.comments.delivered']

const shown = (event: EventView): boolean =>
  !NOISE.includes(event.type) &&
  !event.type.startsWith('forge.write.') &&
  (event.kind === 'owner' || event.kind === 'factory' || event.kind === 'criteria' || event.enters !== null)

export const eventsOfStages = (events: EventView[]): FeedEvent[] => {
  let stage: Stage = 'intake'
  return events.flatMap((event) => {
    const at = stage
    if (event.enters !== null) stage = event.enters
    return shown(event) ? [{ type: 'event' as const, id: event.id, stage: at, at: event.at, text: event.label }] : []
  })
}

const keyOf = (item: FeedItem): string => (item.type === 'event' ? item.at : (item.startedAt ?? item.beatAt))

export const runFeed = (input: { runs: RunView[]; events: EventView[]; steering: SteerView[] }): FeedItem[] => {
  const rounds = roundsOf(input.runs)
  const runs: FeedRun[] = input.runs.map((run, index) => ({
    type: 'run',
    id: run.id,
    stage: run.stage,
    role: run.role,
    status: run.status,
    round: rounds[index] ?? 1,
    startedAt: run.startedAt,
    endedAt: run.finishedAt,
    beatAt: run.beatAt,
    error: run.error,
    steps: stepsOf(run, input.steering),
  }))
  return [...runs, ...eventsOfStages(input.events)].sort((a, b) => keyOf(a).localeCompare(keyOf(b)))
}

export const feedOfStage = (feed: FeedItem[], stage: Stage): FeedItem[] => feed.filter((item) => item.stage === stage)
