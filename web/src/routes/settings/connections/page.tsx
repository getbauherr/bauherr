import { useLoaderData, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { adminOf } from '@/api/session'
import type { ConnectionsView } from '@/api/types/pages'
import { ConnectionsTable } from '@/components/connections/ConnectionsTable'
import { ConnectionWebhook } from '@/components/ConnectionWebhook'
import { EmptyState } from '@/components/EmptyState'
import { ConnectionForm } from '@/components/SettingsConnectionForm'
import { Card } from '@/components/ui/card'
import { useMe } from '@/lib/shell-context'

export async function loader(args: LoaderFunctionArgs) {
  return adminOf(args).current ? api.get<ConnectionsView>('/api/settings/connections') : null
}

export function Component() {
  const view = useLoaderData<typeof loader>()
  const workspace = useMe().current
  if (!view) return <EmptyState text="You have no Workspace yet." />
  const { connections, webhooks: hooks, presets } = view
  const unused = { hasSecret: false, deliveredAt: null }
  return (
    <>
      <h2 className="heading">Connections</h2>
      {!connections.length && <EmptyState text={`${workspace?.name} has no Connections yet.`} />}
      {connections.length > 0 && <ConnectionsTable connections={connections} presets={presets} />}
      {connections
        .filter((c) => c.kind !== 'llm-provider')
        .map((c) => (
          <ConnectionWebhook key={c.id} connection={c} webhook={hooks[c.id] ?? unused} />
        ))}
      <Card asChild className="gap-4">
        <section>
          <h2 className="heading">Add Connection</h2>
          <ConnectionForm presets={presets} submit="Add Connection" reset primary />
        </section>
      </Card>
    </>
  )
}
