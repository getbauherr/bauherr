import type { TicketView } from '../../../../core/views/ticket'
import type { TicketRelations } from '../../../../core/views/ticket-relations'
import { ActivityList } from './ActivityList'
import { RestoreControl } from './RestoreControl'
import { SideColumn } from './SideColumn'
import { StatusBlock, WorkingCard } from './StatusBlock'

type Props = { view: TicketView; relations: TicketRelations | null; may: boolean; status: boolean }

export function ActivityTab({ view, relations, may, status }: Props) {
  const quiet = status && view.stage !== 'intake' && view.card === null
  const Status = may && view.canGoBack ? WorkingCard : StatusBlock
  return (
    <div className="grid items-start gap-6 py-4 lg:grid-cols-[minmax(0,1fr)_320px]">
      <div className="grid min-w-0 gap-4">
        {quiet && <Status view={view} />}
        <ActivityList events={view.events} repo={view.record.source.repo} files={view.commentFiles} />
        <RestoreControl view={view} may={may} />
      </div>
      <SideColumn view={view} relations={relations} may={may} />
    </div>
  )
}
