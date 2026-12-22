import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api, NotFound } from '@/api/client'
import { idOf, meOf } from '@/api/session'
import type { ConnectView } from '@/api/types/pages'
import { AutoRefresh } from '@/components/AutoRefresh'
import { ConnectSteps } from '@/components/connect/ConnectSteps'
import { FirstLookTables } from '@/components/connect/FirstLookTables'
import { RepositoryOffers } from '@/components/connect/RepositoryOffers'
import { RiskAreaList } from '@/components/connect/RiskAreaList'
import { SwitchOnBar } from '@/components/connect/SwitchOnBar'
import { EmptyState } from '@/components/EmptyState'
import Link from '@/components/Link'
import { PageTitle } from '@/components/PageTitle'
import { Badge } from '@/components/ui/badge'
import { Card } from '@/components/ui/card'
import { SOURCE_TABLES } from '@/lib/change-tables'
import { phaseOf } from '@/lib/connect-phase'
import { useMe } from '@/lib/shell-context'

const NOTE = 'The import is still running, so these counts are not final yet.'

export async function loader(args: LoaderFunctionArgs) {
  if (!meOf(args).current) return null
  const id = idOf(args.params.id)
  if (!id) throw new NotFound()
  return api.get<ConnectView>(`/api/settings/products/${id}/connect`)
}

export function Component() {
  const view = useLoaderData<typeof loader>()
  const { admin } = useMe()
  if (!view) return <EmptyState text="You have no Workspace yet." />
  const { product, look } = view
  const { id } = product
  const { syncCompleted } = look.repository
  const phase = phaseOf({ sources: product.sources.length, syncCompleted, active: product.state === 'active' })
  return (
    <div className="flex flex-col gap-4">
      <PageTitle>{`Connect ${product.name}`}</PageTitle>
      <div className="flex min-w-0 flex-col gap-1">
        <p className="small text-muted-foreground">
          <Link href="/settings/products">Products</Link> /{' '}
          <Link href={`/settings/products/${id}`}>{product.name}</Link>
        </p>
        <div className="flex flex-wrap items-center gap-3">
          <h2 className="title">Connect {product.name}</h2>
          <Badge variant={product.state === 'active' ? 'ok' : 'neutral'}>
            {product.state === 'active' ? 'Active' : 'Observing'}
          </Badge>
        </div>
      </div>
      <ConnectSteps product={product} look={look} phase={phase} />
      {phase === 1 ? (
        <EmptyState
          text="This Product has no repository yet. Add one to import its issues and pull requests."
          action={{ href: `/settings/products/${id}#repository`, label: 'Add a repository' }}
        />
      ) : (
        <div className="flex flex-col gap-4">
          <Card className="gap-0 p-0">
            <div className="flex flex-col gap-6 p-6">
              {!syncCompleted && <p role="status" className="small text-warn">{NOTE}</p>}
              <FirstLookTables look={look} />
            </div>
            <SwitchOnBar product={product} admin={admin} />
          </Card>
          <div className="flex flex-col gap-4">
            <RepositoryOffers repository={look.repository} product={product.id} admin={admin} />
            <RiskAreaList product={product} />
          </div>
        </div>
      )}
      {phase === 2 && <AutoRefresh tables={SOURCE_TABLES} />}
    </div>
  )
}
