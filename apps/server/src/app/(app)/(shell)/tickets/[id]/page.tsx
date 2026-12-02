import { mayDecide } from '../../../../../core/decide'
import { RecordNotFound } from '../../../../../core/record/errors'
import { ticket, type TicketView } from '../../../../../core/views/ticket'
import { loadTicketRelations, type TicketRelations } from '../../../../../core/views/ticket-relations'
import { AutoRefresh } from '../../../components/AutoRefresh'
import { EmptyState } from '../../../components/EmptyState'
import { PageFrame } from '../../../components/PageFrame'
import { PageTitle } from '../../../components/PageTitle'
import { ActivityTab } from '../../../components/ticket/ActivityTab'
import { ChatTabBody } from '../../../components/ticket/ChatTabBody'
import { DropTicket } from '../../../components/ticket/DropTicket'
import { TicketHeader } from '../../../components/ticket/TicketHeader'
import { TicketTabs } from '../../../components/ticket/TicketTabs'
import { TICKET_TABLES } from '../../../lib/change-tables'
import { currentWorkspace, payloadClient } from '../../../lib/session'
import { landingTab, parseTab, waitingTab } from '../../../lib/ticket'

export const dynamic = 'force-dynamic'

type Props = { params: Promise<{ id: string }>; searchParams: Promise<{ tab?: string; proof?: string }> }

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
  const { tab, proof } = await searchParams
  const current = parseTab(tab) ?? landingTab(view)
  const waits = waitingTab(view)
  const may = mayDecide({ id: String(user.id), role: user.role, workspaceIds: [workspace.id] }, workspace.id)
  const drop = may && view.canArchive ? dropOf(view, relations) : undefined
  return (
    <PageFrame>
      <PageTitle>{`#${view.number}`}</PageTitle>
      <TicketHeader view={view} relations={relations} waits={waits !== null} drop={drop} />
      <TicketTabs recordId={recordId} current={current} waits={waits} />
      {current === 'activity' ? (
        <ActivityTab view={view} relations={relations} may={may} />
      ) : (
        <ChatTabBody view={view} workspace={workspace.id} tab={current} proof={proof} may={may} />
      )}
      <AutoRefresh tables={TICKET_TABLES} />
    </PageFrame>
  )
}
