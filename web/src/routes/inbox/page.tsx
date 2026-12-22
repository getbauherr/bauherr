import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf } from '@/api/session'
import type { InboxView } from '@/api/types/pages'
import { AutoRefresh } from '@/components/AutoRefresh'
import { EmptyState } from '@/components/EmptyState'
import { InboxList } from '@/components/inbox/InboxList'
import { PageFrame } from '@/components/PageFrame'
import { BOARD_TABLES } from '@/lib/change-tables'
import { pagingOf, rowOf } from '@/lib/inbox-entries'

export async function loader(args: LoaderFunctionArgs) {
  return meOf(args).current ? api.get<InboxView>('/api/inbox') : null
}

export function Component() {
  const inbox = useLoaderData<typeof loader>()
  if (!inbox) return <EmptyState text="You have no Workspace yet." />
  const { you } = inbox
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
