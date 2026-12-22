import { redirect, useLoaderData, useSearchParams, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { idOf, orNull } from '@/api/session'
import type { TicketPage } from '@/api/types/pages'
import { AutoRefresh } from '@/components/AutoRefresh'
import { EmptyState } from '@/components/EmptyState'
import { PageFrame } from '@/components/PageFrame'
import { PageTitle } from '@/components/PageTitle'
import { StageView } from '@/components/stage/StageView'
import { DropTicket } from '@/components/ticket/DropTicket'
import { TicketHeader } from '@/components/ticket/TicketHeader'
import type { TicketView } from '@/core/views/ticket'
import type { TicketRelations } from '@/core/views/ticket-relations'
import { TICKET_TABLES } from '@/lib/change-tables'
import { legacyTicketUrl } from '@/lib/legacy-ticket-url'
import { useMe } from '@/lib/shell-context'
import { selectStage, waitingStage } from '@/lib/stage'

export async function loader({ params, request }: LoaderFunctionArgs) {
  const moved = legacyTicketUrl(new URL(request.url))
  if (moved) return redirect(`${moved.pathname}${moved.search}`)
  const recordId = idOf(params.id)
  return recordId ? api.get<TicketPage>(`/api/tickets/${recordId}`).catch(orNull) : null
}

const dropOf = (view: TicketView, relations: TicketRelations | null) => (
  <DropTicket
    recordId={view.recordId}
    number={view.number}
    openParts={relations?.parts.tickets.filter((part) => !part.finished) ?? []}
  />
)

const GONE = { href: '/', label: 'Back to the Factory' }

export function Component() {
  const page = useLoaderData<typeof loader>()
  const [query] = useSearchParams()
  const { admin } = useMe()
  if (!page) return <EmptyState text="This ticket does not exist." action={GONE} />
  const { view, relations, feed, steer, builtShape, may } = page
  const selected = selectStage(view, query.get('stage') ?? undefined)
  const waits = waitingStage(view)
  const drop = may && view.canArchive ? dropOf(view, relations) : undefined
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
        relations={relations}
        steer={steer}
        builtShape={builtShape}
        stage={selected}
        proof={query.get('proof') ?? undefined}
        may={may}
        admin={admin}
        feed={feed}
        waits={waits}
        handoff={query.get('handoff') === '1'}
      />
      <AutoRefresh tables={TICKET_TABLES} />
    </PageFrame>
  )
}
