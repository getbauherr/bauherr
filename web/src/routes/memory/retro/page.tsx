import { useLoaderData, useSearchParams, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { queryOf } from '@/api/session'
import type { RetroStartView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { PageTitle } from '@/components/PageTitle'
import { StartForm } from '@/components/retro/StartForm'

export function loader({ request }: LoaderFunctionArgs) {
  return api.get<RetroStartView>(
    '/api/retros/start',
    queryOf(request, 'product', 'range', 'tag', 'from', 'to', 'since'),
  )
}

export function Component() {
  const data = useLoaderData<typeof loader>()
  const params = Object.fromEntries(useSearchParams()[0])
  if (!data) return <EmptyState text="Connect a repository to a Product before you hold a Retro." />
  return (
    <>
      <PageTitle>Start a Retro</PageTitle>
      <h1 className="title">Start a Retro for {data.product.name}</h1>
      <StartForm data={data} params={params} />
    </>
  )
}
