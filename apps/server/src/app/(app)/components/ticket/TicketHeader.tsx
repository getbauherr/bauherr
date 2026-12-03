import { ArrowUpRightIcon } from 'lucide-react'
import Link from 'next/link'
import type { ReactNode } from 'react'
import { STAGES, type Stage } from '../../../../core/events'
import type { TicketRelations } from '../../../../core/views/ticket-relations'
import type { TicketView } from '../../../../core/views/ticket'
import { STAGE_NAMES } from '../../lib/factory'
import { adoptedLine } from '../../lib/ticket'
import { BlockedChip } from './BlockedChip'
import { StatusChip } from '../StatusChip'
import { TicketRef } from '../TicketRef'

const STEP = ['text-ok', 'font-medium text-foreground', undefined]

const PATH: Stage[] = STAGES.filter((stage) => stage !== 'done')

const ADOPTED_PATH: Stage[] = PATH.filter((stage) => stage !== 'intake' && stage !== 'build')

function StagePath({ stage, steps }: { stage: Stage; steps: Stage[] }) {
  const at = stage === 'done' ? steps.length : steps.indexOf(stage)
  return (
    <nav aria-label="Stage path">
      <ol className="small m-0 flex list-none flex-wrap items-center gap-2 p-0 text-muted-foreground">
        {steps.map((entry, index) => (
          <li key={entry} aria-current={index === at ? 'step' : undefined} className="flex items-center gap-2">
            {index > 0 && <span aria-hidden>›</span>}
            <span className={STEP[Math.sign(index - at) + 1]}>
              {index < at ? `✓ ${STAGE_NAMES[entry]}` : STAGE_NAMES[entry]}
              {index < at && <span className="sr-only"> (done)</span>}
            </span>
          </li>
        ))}
      </ol>
    </nav>
  )
}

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

type Props = { view: TicketView; relations: TicketRelations | null; waits: boolean; drop?: ReactNode }

export function TicketHeader({ view, relations, waits, drop }: Props) {
  return (
    <div className="bg-background sticky top-(--hold-bar,0px) z-20 grid gap-3 pb-2">
      <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
        <div className="flex min-w-0 flex-wrap items-center gap-3">
          <Link href="/" className="text-primary hover:underline">Factory</Link>
          <TicketRef recordId={view.recordId} number={view.number} />
          <h1 className="title">{view.title}</h1>
          {!waits && <StatusChip status={view.status} closedAs={view.closedAs} noSession={view.noSession} />}
          {relations && <BlockedChip blockers={relations.groups['blocked-by']} />}
          {view.adopted && <span className="small text-muted-foreground">{adoptedLine(view.adopted)}</span>}
        </div>
        <div className="flex flex-wrap items-center gap-4">
          <ForgeLinks view={view} />
          {drop}
        </div>
      </div>
      {view.closedAs === null && <StagePath stage={view.stage} steps={view.adopted ? ADOPTED_PATH : PATH} />}
    </div>
  )
}
