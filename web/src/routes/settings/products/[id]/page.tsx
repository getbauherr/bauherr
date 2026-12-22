import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api, NotFound } from '@/api/client'
import { idOf, meOf } from '@/api/session'
import type { ProductPageView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import Link from '@/components/Link'
import { PageTitle } from '@/components/PageTitle'
import { AlertsSection } from '@/components/product/AlertsSection'
import { GatesSection } from '@/components/product/GatesSection'
import { IntakeSection } from '@/components/product/IntakeSection'
import { ProofSection } from '@/components/product/ProofSection'
import { ReadinessSection } from '@/components/product/ReadinessSection'
import { ReleasesSection } from '@/components/product/ReleasesSection'
import { RemoveDoc } from '@/components/product/RemoveDoc'
import { RepositorySection } from '@/components/product/RepositorySection'
import { SettingsSection } from '@/components/SettingsParts'
import { ticketsMessage } from '@/lib/settings-guards'
import { useMe } from '@/lib/shell-context'

export async function loader(args: LoaderFunctionArgs) {
  if (!meOf(args).current) return null
  const id = idOf(args.params.id)
  if (!id) throw new NotFound()
  return api.get<ProductPageView>(`/api/settings/products/${id}`)
}

type Danger = NonNullable<ProductPageView['danger']>

function DangerZone({ product, tickets, blocked }: Danger & { product: number }) {
  return (
    <SettingsSection id="danger" title="Delete Product">
      {tickets > 0 ? (
        <p className="small text-muted-foreground">{ticketsMessage(tickets)}</p>
      ) : blocked ? (
        <p className="small text-muted-foreground">
          Cannot delete yet: still referenced by {blocked}. Remove those first.
        </p>
      ) : (
        <>
          <p className="small text-muted-foreground">
            Permanently deletes this Product. It must have nothing attached: no repositories or ticket sources.
          </p>
          <RemoveDoc collection="products" id={product} label="Delete Product" />
        </>
      )}
    </SettingsSection>
  )
}

export function Component() {
  const view = useLoaderData<typeof loader>()
  const { admin } = useMe()
  if (!view) return <EmptyState text="You have no Workspace yet." />
  const { product, readiness: ready, connections, alerts, forgeChecks, danger } = view
  return (
    <div className="flex flex-col gap-4">
      <PageTitle>{product.name}</PageTitle>
      <div className="flex min-w-0 flex-col gap-1">
        <p className="small text-muted-foreground">
          <Link href="/settings/products">Products</Link> / {product.name}
        </p>
        <h2 className="title">{product.name}</h2>
      </div>
      {!admin && <p className="small text-muted-foreground">Only an Admin can change Product settings.</p>}
      {ready && <ReadinessSection product={product.id} view={ready} admin={admin} />}
      {ready && <ReleasesSection product={product} view={ready} admin={admin} />}
      <RepositorySection product={product} connections={connections} admin={admin} />
      <IntakeSection product={product} admin={admin} />
      <GatesSection product={product} admin={admin} />
      <AlertsSection product={product.id} state={alerts} admin={admin} />
      <ProofSection product={product} forgeChecks={forgeChecks} admin={admin} />
      <p className="small text-muted-foreground">
        What the factory remembers for this Product is on the{' '}
        <Link href={`/memory?product=${product.id}`} className="text-primary hover:underline">
          Memory page
        </Link>
        .
      </p>
      {danger && <DangerZone product={product.id} {...danger} />}
    </div>
  )
}
