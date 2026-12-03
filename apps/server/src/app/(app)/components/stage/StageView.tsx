import type { ReactNode } from 'react'
import type { Stage } from '../../../../core/events'
import type { TicketView } from '../../../../core/views/ticket'
import { feedOfStage, type FeedItem } from '../../../../core/views/run-feed'
import { ChatTabBody } from '../ticket/ChatTabBody'
import { Card, Facts } from '../ticket/Section'
import { StagingNow } from '../ticket/StagingNow'
import { Handoff } from './Handoff'
import { panelTab, showsPanel } from '../../lib/stage'
import { StageAside } from './StageAside'
import { RunsFolded, Timeline } from './Timeline'

type Props = {
  view: TicketView
  workspace: number
  stage: Stage
  proof: string | undefined
  may: boolean
  admin: boolean
  feed: FeedItem[]
  waits: Stage | null
  handoff: boolean
}

function RunsView({ view, items, may, admin }: { view: TicketView; items: FeedItem[]; may: boolean; admin: boolean }) {
  return (
    <div className="grid items-start gap-5 py-2 lg:grid-cols-[minmax(0,2fr)_minmax(300px,1fr)]">
      <div className="grid min-w-0 gap-5">
        <Timeline items={items} recordId={view.recordId} may={may} />
        <Handoff view={view} />
      </div>
      <StageAside view={view} admin={admin} />
    </div>
  )
}

function Past({ title, rows, items }: { title: string; rows: [string, ReactNode][]; items: FeedItem[] }) {
  return (
    <div className="grid gap-4 py-2">
      <Card>
        <h2 className="m-0 text-base font-semibold">{title}</h2>
        <Facts rows={rows} />
      </Card>
      <RunsFolded items={items} />
    </div>
  )
}

const issueRow = (view: TicketView): [string, ReactNode] => [
  'Issue',
  view.source ? `#${view.source.number} ${view.source.title}` : `#${view.number}`,
]

function Ship({ view, items }: { view: TicketView; items: FeedItem[] }) {
  const pull = view.pullRequest
  const rows: [string, ReactNode][] = [
    issueRow(view),
    ['Pull request', pull ? `#${pull.number} ${pull.state}` : 'None yet'],
    ['Staging', view.staging ? <StagingNow key="staging" staging={view.staging} /> : 'Not confirmed yet'],
    ['Production', 'Waits for the release, a Product switch'],
  ]
  return <Past title="Merge and deploy" rows={rows} items={items} />
}

export async function StageView({ view, workspace, stage, proof, may, admin, feed, waits, handoff }: Props) {
  const items = feedOfStage(feed, stage)
  const panel = (tab: 'brief' | 'result') => (
    <ChatTabBody
      view={view}
      workspace={workspace}
      tab={tab}
      proof={proof}
      may={may}
      below={
        <>
          <RunsFolded items={items} />
          {stage === 'build' && handoff && <Handoff view={view} />}
        </>
      }
    />
  )
  if (showsPanel(view, stage, waits)) return panel(panelTab(view, stage))
  if (stage === 'intake') return <Past title="Intake check" rows={[issueRow(view)]} items={items} />
  if (stage === 'ship') return <Ship view={view} items={items} />
  return <RunsView view={view} items={items} may={may} admin={admin} />
}
