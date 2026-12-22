import { StartConversation } from '@/components/conversation/StartConversation'
import { EmptyState } from '@/components/EmptyState'
import { PageTitle } from '@/components/PageTitle'
import { useMe } from '@/lib/shell-context'

export function Component() {
  const workspace = useMe().current
  if (!workspace) return <EmptyState text="There is no Workspace yet." action={{ href: '/', label: 'Back' }} />
  return (
    <>
      <PageTitle>Conversations</PageTitle>
      <div className="grid gap-4 p-6">
        <h1>Conversations</h1>
        <StartConversation workspace={workspace.id} />
      </div>
    </>
  )
}
