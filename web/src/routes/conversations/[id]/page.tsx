import { useLoaderData, useParams, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { idOf, orNull } from '@/api/session'
import type { Messages } from '@/api/types/pages'
import { ConversationView } from '@/components/conversation/ConversationView'
import { EmptyState } from '@/components/EmptyState'
import { PageTitle } from '@/components/PageTitle'

const GONE = { href: '/conversations', label: 'Back to Conversations' }

export async function loader({ params }: LoaderFunctionArgs) {
  const id = idOf(params.id)
  return id ? api.get<Messages>(`/api/conversations/${id}`).catch(orNull) : null
}

export function Component() {
  const found = useLoaderData<typeof loader>()
  const id = Number(useParams().id)
  if (!found) return <EmptyState text="This conversation does not exist." action={GONE} />
  return (
    <>
      <PageTitle>{`Conversation ${id}`}</PageTitle>
      <div className="mx-auto flex h-[calc(100dvh-8rem)] w-full max-w-3xl flex-col gap-4 p-6">
        <h1>{`Conversation ${id}`}</h1>
        <ConversationView conversationId={id} initial={found.messages} />
      </div>
    </>
  )
}
