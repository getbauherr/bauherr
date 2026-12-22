import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf, queryOf } from '@/api/session'
import type { InsightsPageView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { CostTable, TopTickets } from '@/components/insights/CostTables'
import { Filters } from '@/components/insights/Filters'
import { ModelCostTable, ModelKpis } from '@/components/insights/ModelCost'
import { SummaryRow } from '@/components/insights/SummaryRow'
import { TimeBars } from '@/components/insights/TimeBars'
import { PageTitle } from '@/components/PageTitle'

export async function loader(args: LoaderFunctionArgs) {
  if (!meOf(args).current) return null
  return api.get<InsightsPageView>('/api/insights', queryOf(args.request, 'days', 'product'))
}

export function Component() {
  const page = useLoaderData<typeof loader>()
  if (!page) return <EmptyState text="You have no Workspace yet." />
  const { view, analyticsUrl } = page
  return (
    <>
      <PageTitle>Insights</PageTitle>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="title">Insights</h1>
        <Filters days={view.days} product={view.product} products={view.products} />
      </div>
      <ModelKpis models={view.models} days={view.days} />
      <ModelCostTable models={view.models} days={view.days} analyticsUrl={analyticsUrl} />
      {view.time.done === 0 ? (
        <EmptyState text={`No ticket was done in the last ${view.days} days. Pick a longer range.`} />
      ) : (
        <>
          <SummaryRow view={view} />
          <TimeBars time={view.time} />
          <CostTable cost={view.cost} outside={view.outside} />
          <TopTickets cost={view.cost} />
        </>
      )}
    </>
  )
}
