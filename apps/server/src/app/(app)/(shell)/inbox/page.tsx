import { isProductOwner } from '../../../../lib/people'
import { loadInbox } from '../../../../core/views/inbox'
import { AutoRefresh } from '../../components/AutoRefresh'
import { EmptyState } from '../../components/EmptyState'
import { InboxList } from '../../components/inbox/InboxList'
import { PageFrame } from '../../components/PageFrame'
import { BOARD_TABLES } from '../../lib/change-tables'
import { INBOX_PAGE, pagingOf, rowOf } from '../../lib/inbox-entries'
import { currentWorkspace, payloadClient } from '../../lib/session'

export const dynamic = 'force-dynamic'

const FIRST = { you: INBOX_PAGE, working: 0, others: 0, done: 0 }

export default async function Inbox() {
  const { user, workspace } = await currentWorkspace()
  if (!workspace || isProductOwner(user)) return <EmptyState text="You have no Workspace yet." />
  const { you } = await loadInbox(await payloadClient(), { workspace: workspace.id, now: new Date() }, FIRST)
  return (
    <PageFrame>
      <div className="flex items-baseline gap-3">
        <h1 className="title">Inbox</h1>
        <span className="mono text-muted-foreground">{you.total} wait on you</span>
      </div>
      <InboxList rows={you.cards.map(rowOf)} paging={pagingOf(you)} />
      <AutoRefresh tables={BOARD_TABLES} />
    </PageFrame>
  )
}
