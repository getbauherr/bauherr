import { useLoaderData, useSearchParams, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { adminOf, queryOf } from '@/api/session'
import type { AuditRow } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { Field } from '@/components/SettingsForm'
import { Button } from '@/components/ui/button'
import { Table } from '@/components/ui/table'

export async function loader(args: LoaderFunctionArgs) {
  if (!adminOf(args).current) return null
  return api.get<AuditRow[]>('/api/settings/audit', queryOf(args.request, 'actor'))
}

export function Component() {
  const rows = useLoaderData<typeof loader>()
  const [sp] = useSearchParams()
  if (!rows) return <EmptyState text="You have no Workspace yet." />
  return (
    <>
      <h2 className="heading">Audit</h2>
      <form className="flex flex-col gap-4" method="get">
        <div className="grid grid-cols-3 gap-4 max-sm:grid-cols-1">
          <Field name="actor" label="Actor" defaultValue={sp.get('actor') ?? ''} />
        </div>
        <div><Button variant="outline">Filter</Button></div>
      </form>
      {!rows.length ? (
        <EmptyState text="No entries match." />
      ) : (
        <Table>
          <thead><tr className="label"><th>When</th><th>Kind</th><th>Actor</th></tr></thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.id}>
                <td className="mono">{r.at ? new Date(r.at).toISOString().slice(0, 19).replace('T', ' ') : '—'}</td>
                <td>{r.kind}</td>
                <td>{r.actor === 'factory' ? <span className="text-muted-foreground">Factory</span> : r.actor}</td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </>
  )
}
