import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { queryOf } from '@/api/session'
import type { NewRequestView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { PageTitle } from '@/components/PageTitle'
import { NewRequest } from '@/components/request/NewRequest'

export function loader({ request }: LoaderFunctionArgs) {
  return api.get<NewRequestView>('/api/requests/new', queryOf(request, 'product', 'draft'))
}

export function Component() {
  const { workspace, products, product, resumed } = useLoaderData<typeof loader>()
  if (workspace === null) return <EmptyState text="You have no Workspace yet." />
  if (product === null) return <EmptyState text="Add a Product first: a request belongs to a Product." />
  return (
    <>
      <PageTitle>New request</PageTitle>
      <div className="mx-auto grid w-full max-w-6xl gap-4 p-6">
        <h1 className="heading m-0">New request</h1>
        <NewRequest workspace={workspace} products={products} product={product} initial={resumed} />
      </div>
    </>
  )
}
