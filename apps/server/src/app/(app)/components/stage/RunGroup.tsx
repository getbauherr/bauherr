import { CheckIcon, ChevronRightIcon, ClockIcon, TriangleAlertIcon } from 'lucide-react'
import { cn } from '@/lib/utils'
import { STAGE_NAMES } from '../../lib/factory'
import { clock, ROLE_WORDS } from '../../lib/ticket'
import { LiveDot } from '../LiveDot'
import { Badge } from '../ui/badge'
import type { FeedRun } from '../../../../core/views/run-feed'
import { SteerBox } from './SteerBox'
import { StepRow } from './StepRow'

type Tone = 'ok' | 'accent' | 'warn' | 'neutral' | 'destructive'

const OUTCOME: Record<string, { word: string; variant: Tone }> = {
  claimed: { word: 'Working', variant: 'accent' },
  queued: { word: 'Queued', variant: 'neutral' },
  submitted: { word: 'Finished', variant: 'ok' },
  failed: { word: 'Failed', variant: 'destructive' },
  expired: { word: 'Expired', variant: 'destructive' },
  released: { word: 'Released', variant: 'neutral' },
}

export const labelOf = (run: FeedRun): string => {
  const role = run.role === 'builder' ? '' : ` ${(ROLE_WORDS[run.role] ?? run.role).toLowerCase()}`
  const round = run.stage === 'build' || run.stage === 'verify' || run.round > 1 ? ` round ${run.round}` : ''
  return `${STAGE_NAMES[run.stage]}${role}${round}`
}

export const durationOf = (from: string, to: string): string => {
  const minutes = Math.max(0, Math.round((Date.parse(to) - Date.parse(from)) / 60_000))
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

export const whenOf = (run: FeedRun): string => {
  if (run.startedAt === null) return `queued ${clock(run.beatAt)}`
  if (run.endedAt === null) return `started ${clock(run.startedAt)}`
  return `${clock(run.startedAt)} to ${clock(run.endedAt)} · ${durationOf(run.startedAt, run.endedAt)}`
}

export const isOpen = (run: FeedRun): boolean => run.status === 'claimed' || run.status === 'queued'

function Title({ run }: { run: FeedRun }) {
  const { word, variant } = OUTCOME[run.status] ?? { word: run.status, variant: 'neutral' }
  return (
    <>
      <strong>{labelOf(run)}</strong>
      <Badge variant={variant}>
        {run.status === 'claimed' && <LiveDot />}
        {word}
      </Badge>
      <span className="small text-muted-foreground">
        {whenOf(run)}
        {run.error && ` · ${run.error}`}
      </span>
    </>
  )
}

export function Steps({ run }: { run: FeedRun }) {
  return (
    <ol className="m-0 grid list-none p-0">
      {run.steps.map((step) => (
        <StepRow key={`${step.at}-${step.kind}-${step.text}`} step={step} />
      ))}
    </ol>
  )
}

export function FoldedRun({ run, open = false }: { run: FeedRun; open?: boolean }) {
  const ok = run.status === 'submitted'
  return (
    <details open={open} data-run={run.id} className="rounded-md border border-border px-3 py-2">
      <summary className="flex cursor-pointer flex-wrap items-center gap-x-3 gap-y-1">
        <span
          className={cn(
            'flex size-5 items-center justify-center rounded-full',
            ok ? 'bg-success text-card' : 'bg-secondary text-muted-foreground',
          )}
        >
          {ok ? <CheckIcon className="size-3" aria-hidden /> : <TriangleAlertIcon className="size-3" aria-hidden />}
        </span>
        <Title run={run} />
        <ChevronRightIcon className="ml-auto size-4 text-muted-foreground" aria-hidden />
      </summary>
      {run.steps.length > 0 && (
        <div className="mt-1">
          <Steps run={run} />
        </div>
      )}
    </details>
  )
}

export function CurrentRun({ run, recordId, may }: { run: FeedRun; recordId: number; may: boolean }) {
  return (
    <li data-run={run.id} className="rounded-lg border border-primary/40 p-4">
      <div className="mb-1 flex flex-wrap items-center gap-3">
        <Title run={run} />
      </div>
      {run.status === 'queued' && (
        <p className="m-0 flex items-center gap-2 py-2 text-muted-foreground">
          <ClockIcon className="size-4" aria-hidden />
          Queued, waiting for a {(ROLE_WORDS[run.role] ?? run.role).toLowerCase()} session.
        </p>
      )}
      <Steps run={run} />
      {may && run.status === 'claimed' && <SteerBox recordId={recordId} />}
    </li>
  )
}
