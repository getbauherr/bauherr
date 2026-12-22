import type { ReactNode } from 'react'
import type { TicketPage } from '@/api/types/pages'
import type { Stage } from '@/core/events'
import type { TicketView } from '@/core/views/ticket'
import type { TicketRelations } from '@/core/views/ticket-relations'
import { feedOfStage, isLive, type FeedItem } from '@/core/views/run-feed'
import { ChatTabBody } from '../ticket/ChatTabBody'
import { Card, Facts } from '../ticket/Section'
import { RestoreControl } from '../ticket/RestoreControl'
import { SideColumn } from '../ticket/SideColumn'
import { StagingNow } from '../ticket/StagingNow'
import { StatusBlock } from '../ticket/StatusBlock'
import { TicketHistory } from '../ticket/TicketHistory'
import { Handoff } from './Handoff'
import { panelTab, showsPanel } from '../../lib/stage'
import { StageAside } from './StageAside'
import { RunsFolded, Timeline } from './Timeline'

type Props = {
  view: TicketView
  relations: TicketRelations | null
  steer: TicketPage['steer']
  builtShape: TicketPage['builtShape']
  stage: Stage
  proof: string | undefined
  may: boolean
  admin: boolean
  feed: FeedItem[]
  waits: Stage | null
  handoff: boolean
}

type Extras = { view: TicketView; relations: TicketRelations | null; may: boolean; hidden?: ReadonlySet<number> }

const live = (view: TicketView): boolean => view.runs.some(isLive)

const quiet = (view: TicketView): boolean => !live(view) && view.stage !== 'intake' && view.card === null

function Footer({ view, may, hidden = new Set() }: Extras) {
  return (
    <>
      <TicketHistory view={view} hidden={hidden} />
      <RestoreControl view={view} may={may} />
    </>
  )
}

const handedOver = (view: TicketView): number[] =>
  view.events.filter((e) => e.type === 'request.commented' || e.type === 'run.comments.delivered').map((e) => e.id)

function RunsView({ items, admin, ...extras }: Extras & { items: FeedItem[]; admin: boolean }) {
  const { view, relations, may } = extras
  const shown = items.flatMap((item) => (item.type === 'event' ? [item.id] : []))
  const hidden = new Set([...shown, ...handedOver(view)])
  return (
    <div className="grid items-start gap-5 py-2 lg:grid-cols-[minmax(0,2fr)_minmax(300px,1fr)]">
      <div className="grid min-w-0 gap-5">
        {quiet(view) && <StatusBlock view={view} />}
        <Timeline items={items} recordId={view.recordId} may={may} />
        <Handoff view={view} />
        <Footer {...extras} hidden={hidden} />
      </div>
      <StageAside view={view} admin={admin}>
        <SideColumn view={view} relations={relations} may={may} />
      </StageAside>
    </div>
  )
}

type PastProps = Extras & { title: string; rows: [string, ReactNode][]; items: FeedItem[] }

function Past({ title, rows, items, ...extras }: PastProps) {
  const { view, relations, may } = extras
  return (
    <div className="grid items-start gap-5 py-2 lg:grid-cols-[minmax(0,2fr)_minmax(300px,1fr)]">
      <div className="grid min-w-0 gap-4">
        {quiet(view) && <StatusBlock view={view} />}
        <Card>
          <h2 className="m-0 text-base font-semibold">{title}</h2>
          <Facts rows={rows} />
        </Card>
        <RunsFolded items={items} />
        <Footer {...extras} />
      </div>
      <SideColumn view={view} relations={relations} may={may} />
    </div>
  )
}

const issueRow = (view: TicketView): [string, ReactNode] => [
  'Issue',
  view.source ? `#${view.source.number} ${view.source.title}` : `#${view.number}`,
]

function Ship({ items, ...extras }: Extras & { items: FeedItem[] }) {
  const { view } = extras
  const pull = view.pullRequest
  const rows: [string, ReactNode][] = [
    issueRow(view),
    ['Pull request', pull ? `#${pull.number} ${pull.state}` : 'None yet'],
    ['Staging', view.staging ? <StagingNow key="staging" staging={view.staging} /> : 'Not confirmed yet'],
    ['Production', 'Waits for the release, a Product switch'],
  ]
  return <Past title="Merge and deploy" rows={rows} items={items} {...extras} />
}

export function StageView(props: Props) {
  const { view, relations, steer, builtShape, stage, proof, may, admin, feed, waits, handoff } = props
  const items = feedOfStage(feed, stage)
  const extras = { view, relations, may }
  const panel = (tab: 'brief' | 'result') => (
    <ChatTabBody
      view={view}
      steer={steer}
      builtShape={builtShape}
      tab={tab}
      proof={proof}
      may={may}
      below={
        <div className="grid gap-4 px-4 py-2">
          <RunsFolded items={items} />
          {stage === 'build' && handoff && <Handoff view={view} />}
          <SideColumn view={view} relations={relations} may={may} />
          <Footer {...extras} />
        </div>
      }
    />
  )
  if (showsPanel(view, stage, waits)) return panel(panelTab(view, stage))
  if (stage === 'intake') return <Past title="Intake check" rows={[issueRow(view)]} items={items} {...extras} />
  if (stage === 'ship') return <Ship items={items} {...extras} />
  return <RunsView items={items} admin={admin} {...extras} />
}
