import { ClockIcon } from 'lucide-react'
import { cn } from '@/lib/utils'
import { isLive, type FeedEvent, type FeedItem, type FeedRun } from '../../../../core/views/run-feed'
import { clock } from '../../lib/ticket'
import { LiveDot } from '../LiveDot'
import { CurrentRun, FoldedRun } from './RunGroup'

export function EventRow({ event }: { event: FeedEvent }) {
  return (
    <li className="small flex items-center gap-3 py-1.5 pl-2.5 text-muted-foreground">
      <span aria-hidden className="size-1.5 shrink-0 rounded-full bg-border" />
      <span className="mono">{clock(event.at)}</span>
      <span className="[overflow-wrap:anywhere]">{event.text}</span>
    </li>
  )
}

type Props = { items: FeedItem[]; recordId: number; may: boolean }

export function Timeline({ items, recordId, may }: Props) {
  const runs = items.filter((item): item is FeedRun => item.type === 'run')
  const live = runs.some(isLive)
  const last = runs.at(-1)
  return (
    <section aria-label="Run timeline" className="rounded-xl border border-border bg-card p-5">
      <div className="mb-2 flex items-center justify-between">
        <h2 className="m-0 text-base font-semibold">Run timeline</h2>
        <span className={cn('small flex items-center gap-1.5', live ? 'text-primary' : 'text-muted-foreground')}>
          {live && <LiveDot />}
          {live ? 'live' : 'history'}
        </span>
      </div>
      {items.length === 0 && (
        <p className="m-0 flex items-center gap-2 py-2 text-muted-foreground">
          <ClockIcon className="size-4" aria-hidden />
          No run in this stage yet.
        </p>
      )}
      <ol className="m-0 grid list-none gap-1 p-0">
        {items.map((item) => {
          if (item.type === 'event') return <EventRow key={`${item.at}-${item.text}`} event={item} />
          if (isLive(item)) return <CurrentRun key={item.id} run={item} recordId={recordId} may={may} />
          return (
            <li key={item.id}>
              <FoldedRun run={item} open={!live && item === last} />
            </li>
          )
        })}
      </ol>
    </section>
  )
}

export function RunsFolded({ items }: { items: FeedItem[] }) {
  const runs = items.filter((item): item is FeedRun => item.type === 'run')
  if (runs.length === 0) return null
  return (
    <section aria-label="Runs in this stage" className="grid gap-2 px-4 py-2">
      <h2 className="label m-0 text-muted-foreground uppercase">Runs in this stage</h2>
      {runs.map((run) => (
        <FoldedRun key={run.id} run={run} open={isLive(run)} />
      ))}
    </section>
  )
}
