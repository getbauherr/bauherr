import type { TicketView } from '../../../../core/views/ticket'
import { ActivityList } from './ActivityList'

type Props = { view: TicketView; hidden: ReadonlySet<number> }

export function TicketHistory({ view, hidden }: Props) {
  const events = view.events.filter((event) => !hidden.has(event.id))
  return (
    <details className="group rounded-md border border-border bg-card">
      <summary className="cursor-pointer px-5 py-3 font-semibold">Ticket history ({events.length} events)</summary>
      <div className="px-2 pb-2">
        <ActivityList events={events} repo={view.record.source.repo} files={view.commentFiles} />
      </div>
    </details>
  )
}
