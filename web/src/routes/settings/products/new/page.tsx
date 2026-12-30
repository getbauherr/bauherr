import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { meOf } from '@/api/session'
import type { ProductsView } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { NewProductForm } from '@/components/NewProductForm'
import { SettingsSection } from '@/components/SettingsParts'
import { useMe } from '@/lib/shell-context'

export async function loader(args: LoaderFunctionArgs) {
  const me = meOf(args)
  return me.current && me.admin ? api.get<ProductsView>('/api/settings/products') : null
}

export function Component() {
  const view = useLoaderData<typeof loader>()
  const me = useMe()
  if (!me.current) return <EmptyState text="You have no Workspace yet." />
  if (!view) return <EmptyState text="Ask an Admin to add one." />
  const { connections } = view
  if (!connections.length)
    return (
      <EmptyState
        text="Bauherr needs access to GitHub or GitLab first."
        action={{ href: '/settings/connections', label: 'Add connection' }}
      />
    )
  return (
    <SettingsSection
      id="new"
      title="Add Product"
      purpose="Name it and point it at its repository; new issues become Tickets."
    >
      <NewProductForm connections={connections} />
    </SettingsSection>
  )
}
