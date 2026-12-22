import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { moreRequests } from '@/api/actions/requests'
import { api } from '@/api/client'
import { queryOf } from '@/api/session'
import type { RequestsView } from '@/api/types/pages'
import type { RequestsMoreQuery } from '@/api/types/requests'
import { EmptyState } from '@/components/EmptyState'
import Link from '@/components/Link'
import { FirstVisit } from '@/components/request/FirstVisit'
import { ProductSwitcher } from '@/components/request/ProductSwitcher'
import { RequestFilters } from '@/components/request/RequestFilters'
import { RequestRows } from '@/components/request/RequestRows'
import { Button } from '@/components/ui/button'

export function loader({ request }: LoaderFunctionArgs) {
  return api.get<RequestsView>('/api/requests', queryOf(request, 'product', 'show'))
}

export function Component() {
  const { products, product, show, counts, list, cursor, staff } = useLoaderData<typeof loader>()
  if (!product || !counts) {
    return (
      <>
        <h1 className="title">Requests</h1>
        <EmptyState text="Nobody has given you a Product yet. Ask your Bauherr to assign one." />
      </>
    )
  }
  const total = counts.open + counts.live + counts.closed
  const more = cursor
    ? {
        product: product.id,
        show,
        cursor,
        left: counts[show] - list.length,
        loadMore: (request: RequestsMoreQuery) => moreRequests({ ...request, staff }),
      }
    : undefined
  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="title">Requests</h1>
        <ProductSwitcher products={products} current={product.id} />
        {total > 0 && (
          <Button asChild className="ml-auto">
            <Link href={`/requests/new?product=${product.id}`}>New request</Link>
          </Button>
        )}
      </div>
      {total === 0 ? (
        <FirstVisit product={product.name} productId={product.id} />
      ) : (
        <>
          <RequestFilters product={product.id} current={show} counts={counts} />
          {list.length === 0 ? (
            <p className="small text-muted-foreground">Nothing here.</p>
          ) : (
            <RequestRows list={list} staff={staff} more={more} />
          )}
        </>
      )}
    </>
  )
}
