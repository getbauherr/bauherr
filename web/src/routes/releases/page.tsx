import { useLoaderData, useSearchParams, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf, queryOf } from '@/api/session'
import type { ReleasesPageView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { PageTitle } from '@/components/PageTitle'
import { PastVersions } from '@/components/releases/PastVersions'
import { ProductPicker } from '@/components/releases/ProductPicker'
import { ReadyList } from '@/components/releases/ReadyList'
import { ReleaseNotes } from '@/components/releases/ReleaseNotes'
import { CheckError, ReleasesUnread } from '@/components/releases/ReleasesCheck'
import { ReleaseSection } from '@/components/releases/ReleaseSection'
import { ReleasesNow } from '@/components/releases/ReleasesNow'
import { useMe } from '@/lib/shell-context'

export async function loader(args: LoaderFunctionArgs) {
  if (!meOf(args).current) return null
  return api.get<ReleasesPageView>('/api/releases', queryOf(args.request, 'product'))
}

export function Component() {
  const page = useLoaderData<typeof loader>()
  const refused = useSearchParams()[0].get('refused') ?? undefined
  const { admin } = useMe()
  if (!page) return <EmptyState text="You have no Workspace yet." />
  return (
    <>
      <PageTitle>Releases</PageTitle>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="title">Releases</h1>
        <ProductPicker products={page.view.products} product={page.view.product?.id ?? null} />
      </div>
      <Body page={page} canCheck={admin} refused={refused} />
    </>
  )
}

type BodyProps = { page: ReleasesPageView; canCheck: boolean; refused: string | undefined }

function Body({ page, canCheck, refused }: BodyProps) {
  const { view } = page
  if (view.product === null) return <EmptyState text="This Workspace has no Product yet." />
  if (view.ready === null) return <ReleasesUnread check={view.check} product={view.product.id} canCheck={canCheck} />
  return (
    <>
      <CheckError check={view.check} />
      <ReleasesNow view={view} />
      <ReadyList ready={view.ready} />
      <ReleaseSection {...page} refused={refused} />
      <ReleaseNotes view={view} />
      <PastVersions past={view.past} />
    </>
  )
}
