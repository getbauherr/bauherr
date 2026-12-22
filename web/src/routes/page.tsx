import { Suspense, use } from 'react'
import { redirect, useLoaderData, useSearchParams, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf, queryOf } from '@/api/session'
import type { FactoryView } from '@/api/types/pages'
import { AutoRefresh } from '@/components/AutoRefresh'
import { EmptyState } from '@/components/EmptyState'
import { ForgeHoldBanner } from '@/components/factory/ForgeHoldBanner'
import { FactoryActions, FactoryBody, FactoryCapacity } from '@/components/factory/FactorySections'
import { BoardSkeleton } from '@/components/skeletons'
import { Skeleton } from '@/components/ui/skeleton'
import { parseView } from '@/lib/board-relations'
import { BOARD_TABLES } from '@/lib/change-tables'
import { parseSearch } from '@/lib/factory'

export function loader(args: LoaderFunctionArgs) {
  const me = meOf(args)
  if (me.productOwner) return redirect('/requests')
  if (!me.current) return null
  return { factory: api.get<FactoryView>('/api/board', queryOf(args.request, 'product', 'relation', 'group')) }
}

function Holds({ factory }: { factory: Promise<FactoryView> }) {
  return <ForgeHoldBanner holds={use(factory).forgeHolds} />
}

export function Component() {
  const data = useLoaderData<typeof loader>()
  const raw = Object.fromEntries(useSearchParams()[0])
  if (!data) return <EmptyState text="You have no Workspace yet." />
  const { factory } = data
  const { show, product } = parseSearch(raw)
  const boardView = parseView(raw)
  return (
    <>
      <Suspense fallback={null}>
        <Holds factory={factory} />
      </Suspense>
      <div className="flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
        <div className="grid gap-1">
          <h1 className="title">Factory</h1>
          <Suspense fallback={<Skeleton className="h-4 w-72" />}>
            <FactoryCapacity factory={factory} />
          </Suspense>
        </div>
        <Suspense fallback={<Skeleton className="h-9 w-48" />}>
          <FactoryActions factory={factory} show={show} product={product} boardView={boardView} />
        </Suspense>
      </div>
      <Suspense fallback={<BoardSkeleton />}>
        <FactoryBody factory={factory} show={show} product={product} boardView={boardView} />
      </Suspense>
      <AutoRefresh tables={BOARD_TABLES} />
    </>
  )
}
