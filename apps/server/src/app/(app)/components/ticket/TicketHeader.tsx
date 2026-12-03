import { ArrowUpRightIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import type { Stage } from '../../../../core/events'
import { isLive } from '../../../../core/views/run-feed'
import type { TicketRelations } from '../../../../core/views/ticket-relations'
import type { TicketView } from '../../../../core/views/ticket'
import { ROLE_WORDS, adoptedLine, clock } from '../../lib/ticket'
import { stageHref, stepsOf } from '../../lib/stage'
import { BlockedChip } from './BlockedChip'
import { StatusChip } from '../StatusChip'
import { BackToBrief } from '../stage/BackToBrief'
import { StopRun } from '../stage/StopRun'
import { Ticking } from '../stage/Ticking'
import { StageStepper } from './StageStepper'

const FORGE = 'small text-primary inline-flex items-center gap-1 hover:underline'

const pullName = (forge: TicketView['record']['source']['forge'], number: number): string =>
  forge === 'github' ? `Pull request #${number}` : `Merge request !${number}`

function ForgeLinks({ view }: { view: TicketView }) {
  const { pullRequest: pull, source, record } = view
  const items = [
    ...(source ? [{ label: `Issue #${source.number}`, url: source.url }] : []),
    ...(pull && pull.url !== '' ? [{ label: pullName(record.source.forge, pull.number), url: pull.url }] : []),
  ]
  return (
    <div className="flex flex-wrap items-center gap-4">
      {items.map((item) => (
        <a key={item.url} href={item.url} className={FORGE} target="_blank" rel="noopener noreferrer">
          {item.label} <ArrowUpRightIcon className="size-3.5" aria-hidden />
          <span className="sr-only">(opens in new tab)</span>
        </a>
      ))}
    </div>
  )
}

type Props = {
  view: TicketView
  relations: TicketRelations | null
  waits: Stage | null
  selected: Stage
  now: string
  may: boolean
  drop?: ReactNode
}

function RunMeta({ view, now }: { view: TicketView; now: string }) {
  const run = view.runs.findLast(isLive)
  if (!run) return null
  const role = (ROLE_WORDS[run.role] ?? run.role).toLowerCase()
  const parts = [role, ...(run.model ? [run.model] : [])]
  const state =
    run.status === 'claimed' && run.startedAt ? (
      <>
        started {clock(run.startedAt)} · <Ticking since={run.beatAt} now={now} />
      </>
    ) : (
      <>queued {clock(run.beatAt)}</>
    )
  return (
    <span className="small text-muted-foreground">
      {parts.join(' · ')} · {state}
    </span>
  )
}

export function TicketHeader({ view, relations, waits, selected, now, may, drop }: Props) {
  const live = view.runs.some(isLive)
  return (
    <div className="bg-background sticky top-(--hold-bar,0px) z-20 grid gap-3 pb-2">
      <div className="flex flex-wrap items-start justify-between gap-x-6 gap-y-2">
        <div className="grid min-w-0 gap-1">
          <div className="flex min-w-0 flex-wrap items-center gap-3">
            <h1 className="title">{view.title}</h1>
            {waits === null && <StatusChip status={view.status} closedAs={view.closedAs} noSession={view.noSession} />}
            {relations && <BlockedChip blockers={relations.groups['blocked-by']} />}
            {view.adopted && <span className="small text-muted-foreground">{adoptedLine(view.adopted)}</span>}
          </div>
          <RunMeta view={view} now={now} />
        </div>
        <div className="flex flex-wrap items-center gap-4">
          <ForgeLinks view={view} />
          {may && view.canGoBack && view.card === null && <BackToBrief recordId={view.recordId} />}
          {may && live && <StopRun recordId={view.recordId} />}
          {drop}
        </div>
      </div>
      {view.closedAs === null && (
        <StageStepper
          stage={view.stage}
          steps={stepsOf(view)}
          working={live}
          links={{ href: (stage) => stageHref(view.recordId, stage), selected, waits }}
        />
      )}
    </div>
  )
}
