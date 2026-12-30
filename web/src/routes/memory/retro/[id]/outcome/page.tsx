import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { applyRetroAction, decideChangeAction, decideTicketAction, editChangeAction } from '@/api/actions/retro'
import { api, NotFound } from '@/api/client'
import { idOf } from '@/api/session'
import type { RetroOutcomeView } from '@/api/types/pages'
import Link from '@/components/Link'
import { PageTitle } from '@/components/PageTitle'
import { RetroOutcome } from '@/components/retro/RetroOutcome'
import { useMe } from '@/lib/shell-context'

export function loader({ params }: LoaderFunctionArgs) {
  const id = idOf(params.id)
  if (!id) throw new NotFound()
  return api.get<RetroOutcomeView>(`/api/retros/${id}/outcome`)
}

export function Component() {
  const retro = useLoaderData<typeof loader>()
  const { admin } = useMe()
  return (
    <>
      <PageTitle>Retro outcome</PageTitle>
      <h1 className="title">Outcome of the Retro: {retro.label}</h1>
      <RetroOutcome
        initial={retro.outcome}
        applied={retro.applied}
        isAdmin={admin}
        repos={retro.repos}
        day={retro.day}
        actions={{
          decideChange: decideChangeAction.bind(null, retro.id),
          editChange: editChangeAction.bind(null, retro.id),
          decideTicket: decideTicketAction.bind(null, retro.id),
          apply: applyRetroAction.bind(null, retro.id),
        }}
      />
      <Link href={`/memory/retro/${retro.id}`} className="small mt-4 block text-primary hover:underline">
        Back to the conversation
      </Link>
    </>
  )
}
