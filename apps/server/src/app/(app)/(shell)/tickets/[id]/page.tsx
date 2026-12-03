import { redirect } from 'next/navigation'
import { mayDecide } from '../../../../../core/decide'
import { RecordNotFound } from '../../../../../core/record/errors'
import { ticket, type TicketView } from '../../../../../core/views/ticket'
import { loadTicketRelations, type TicketRelations } from '../../../../../core/views/ticket-relations'
import { AutoRefresh } from '../../../components/AutoRefresh'
import { EmptyState } from '../../../components/EmptyState'
import { PageFrame } from '../../../components/PageFrame'
import { PageTitle } from '../../../components/PageTitle'
import { StageView } from '../../../components/stage/StageView'
import { ActivityTab } from '../../../components/ticket/ActivityTab'
import { DropTicket } from '../../../components/ticket/DropTicket'
import { TicketHeader } from '../../../components/ticket/TicketHeader'
import { TICKET_TABLES } from '../../../lib/change-tables'
import { currentWorkspace, payloadClient } from '../../../lib/session'
import { legacyStage, selectStage, showsPanel, stageHref, waitingStage } from '../../../lib/stage'
import { runFeed } from '../../../../../core/views/run-feed'

export const dynamic = 'force-dynamic'

type Query = { tab?: string; stage?: string; proof?: string; handoff?: string }

type Props = { params: Promise<{ id: string }>; searchParams: Promise<Query> }

const dropOf = (view: TicketView, relations: TicketRelations | null) => (
  <DropTicket
    recordId={view.recordId}
    number={view.number}
    openParts={relations?.parts.tickets.filter((part) => !part.finished) ?? []}
  />
)

const GONE = { href: '/', label: 'Back to the Factory' }

export default async function TicketPage({ params, searchParams }: Props) {
  const { user, workspace } = await currentWorkspace()
  const recordId = Number((await params).id)
  if (!workspace || !Number.isInteger(recordId) || recordId <= 0) {
    return <EmptyState text="This ticket does not exist." action={GONE} />
  }
  const payload = await payloadClient()
  const [view, relations] = await Promise.all([
    ticket(payload, { workspace: workspace.id, recordId }).catch((error: unknown) => {
      if (error instanceof RecordNotFound) return null
      throw error
    }),
    loadTicketRelations(payload, workspace.id, recordId),
  ])
  if (!view) return <EmptyState text="This ticket does not exist." action={GONE} />
  const { tab, stage, proof, handoff } = await searchParams
  const legacy = legacyStage(tab, view)
  if (legacy !== null) redirect(`${stageHref(recordId, legacy)}${proof ? `&proof=${encodeURIComponent(proof)}` : ''}`)
  const selected = selectStage(view, stage)
  const waits = waitingStage(view)
  const may = mayDecide({ id: String(user.id), role: user.role, workspaceIds: [workspace.id] }, workspace.id)
  const drop = may && view.canArchive ? dropOf(view, relations) : undefined
  const feed = runFeed(view)
  return (
    <PageFrame>
      <PageTitle>{`#${view.number}`}</PageTitle>
      <TicketHeader
        view={view}
        relations={relations}
        waits={waits}
        selected={selected}
        now={new Date().toISOString()}
        may={may}
        drop={drop}
      />
      <StageView
        view={view}
        workspace={workspace.id}
        stage={selected}
        proof={proof}
        may={may}
        admin={user.role === 'admin'}
        feed={feed}
        waits={waits}
        handoff={handoff === '1'}
      />
      <ActivityTab view={view} relations={relations} may={may} status={!showsPanel(view, selected, waits)} />
      <AutoRefresh tables={TICKET_TABLES} />
    </PageFrame>
  )
}
