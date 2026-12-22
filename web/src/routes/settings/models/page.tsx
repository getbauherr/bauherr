import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { saveModels } from '@/api/actions/settings'
import { api } from '@/api/client'
import { adminOf } from '@/api/session'
import type { ModelsView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { GatewayStatus } from '@/components/gateway/GatewayStatus'
import { PricesStatus } from '@/components/gateway/PricesStatus'
import { BudgetSection, TiersSection } from '@/components/models/ModelSections'
import { SettingsForm } from '@/components/SettingsForm'

export async function loader(args: LoaderFunctionArgs) {
  return adminOf(args).current ? api.get<ModelsView>('/api/settings/models') : null
}

export function Component() {
  const view = useLoaderData<typeof loader>()
  if (!view) return <EmptyState text="You have no Workspace yet." />
  const { workspace: w, prices, gateway } = view
  const usd = w.budgetUnit === 'usd'
  return (
    <>
      <h2 className="heading">Models &amp; budget</h2>
      <SettingsForm action={saveModels} submit="Save" primary bar>
        <BudgetSection w={w} usd={usd} />
        <TiersSection w={w} />
      </SettingsForm>
      <PricesStatus prices={prices} admin />
      <section id="gateway" aria-label="Gateway" className="flex flex-col gap-2">
        <h3 className="heading">Gateway</h3>
        <GatewayStatus status={gateway} />
      </section>
    </>
  )
}
