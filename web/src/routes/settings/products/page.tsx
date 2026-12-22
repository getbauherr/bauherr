import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf } from '@/api/session'
import type { ProductsView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import Link from '@/components/Link'
import { StatusWord } from '@/components/SettingsParts'
import { Button } from '@/components/ui/button'
import { Table } from '@/components/ui/table'
import { useMe } from '@/lib/shell-context'

export async function loader(args: LoaderFunctionArgs) {
  return meOf(args).current ? api.get<ProductsView>('/api/settings/products') : null
}

const PHONE_CARDS =
  'max-sm:[&_thead]:hidden max-sm:[&_tbody]:block max-sm:[&_tr]:block ' +
  'max-sm:[&_tr]:border-t max-sm:[&_tr]:border-border max-sm:[&_tr]:px-4 ' +
  'max-sm:[&_tr]:py-3 max-sm:[&_td]:block max-sm:[&_td]:border-0! ' +
  'max-sm:[&_td]:px-0! max-sm:[&_td]:py-1! ' +
  'max-sm:[&_td[data-label]]:before:text-muted-foreground ' +
  "max-sm:[&_td[data-label]]:before:content-[attr(data-label)_':_']"

export function Component() {
  const view = useLoaderData<typeof loader>()
  const { admin } = useMe()
  if (!view) return <EmptyState text="You have no Workspace yet." />
  const { products } = view
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="heading">Products</h2>
        {admin && (
          <Button asChild>
            <Link href="/settings/products/new">Add Product</Link>
          </Button>
        )}
      </div>
      {!products.length ? (
        admin ? (
          <EmptyState
            text="Add your first Product to let Bauherr work on a repository."
            action={{ href: '/settings/products/new', label: 'Add Product' }}
          />
        ) : (
          <EmptyState text="No Products yet. Ask an Admin to add one." />
        )
      ) : (
        <Table className={PHONE_CARDS}>
          <thead>
            <tr>
              <th>Product</th>
              <th>Repository</th>
              <th>Setup</th>
            </tr>
          </thead>
          <tbody>
            {products.map((p) => (
              <tr key={p.id}>
                <td>
                  <Link href={`/settings/products/${p.id}`}>{p.name}</Link>
                  <div className="mono text-muted-foreground small">{p.slug}</div>
                </td>
                <td className="mono" data-label="Repository">
                  {p.repositories.map((r) => r.fullName).join(', ')}
                </td>
                <td data-label="Setup">
                  <StatusWord tone={p.setup.open ? 'warn' : 'ok'}>
                    {p.setup.open ? `${p.setup.open} ${p.setup.open === 1 ? 'step' : 'steps'} left` : 'Ready'}
                  </StatusWord>
                </td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </>
  )
}
