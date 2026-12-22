import { useLoaderData } from 'react-router'
import { createWorkspace, restoreWorkspaceAction, rotateWorkspaceKey, saveGeneral } from '@/api/actions/settings'
import { api } from '@/api/client'
import type { ArchivedWorkspace, DeleteImpact, WorkspaceView } from '@/api/types/pages'
import { DeleteWorkspace } from '@/components/DeleteWorkspace'
import { EmptyState } from '@/components/EmptyState'
import { LegacyAnchors } from '@/components/LegacyAnchors'
import { Field, SettingsForm } from '@/components/SettingsForm'
import { Input } from '@/components/ui/input'
import { Table } from '@/components/ui/table'
import { useMe } from '@/lib/shell-context'

export function loader() {
  return api.get<WorkspaceView>('/api/settings/workspace')
}

const SECTION = 'flex flex-col gap-4'
const PAIR = 'grid grid-cols-2 gap-4 max-sm:grid-cols-1'

const NewWorkspace = () => (
  <section id="new-workspace" className={SECTION}>
    <h2 className="heading">New Workspace</h2>
    <SettingsForm action={createWorkspace} submit="Create Workspace" reset>
      <div className={PAIR}>
        <Field name="name" label="Name" required />
        <Field name="slug" label="Slug" hint="Lowercase letters, digits and dashes; defaults to the name." />
      </div>
    </SettingsForm>
  </section>
)

const Archived = ({ list }: { list: ArchivedWorkspace[] }) =>
  list.length > 0 && (
    <section id="archived" className={SECTION}>
      <h2 className="heading">Archived Workspaces</h2>
      <p className="small text-muted-foreground">
        Restorable until the date shown. Keys are not restored: mint new ones after restoring.
      </p>
      <Table>
        <tbody>
          {list.map((a) => (
            <tr key={a.id}>
              <th>{a.name}</th>
              <td>Restorable until {new Date(a.purgeAt).toLocaleDateString('en-GB', { dateStyle: 'medium' })}</td>
              <td>
                <SettingsForm action={restoreWorkspaceAction} submit="Restore" inline>
                  <Input type="hidden" name="id" value={a.id} />
                </SettingsForm>
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </section>
  )

function GeneralSection({ admin, name }: { admin: boolean; name: string }) {
  return admin ? (
    <SettingsForm action={saveGeneral} submit="Save" primary>
      <Field name="name" label="Name" defaultValue={name} />
    </SettingsForm>
  ) : (
    <Table>
      <tbody>
        <tr>
          <th>Name</th>
          <td>{name}</td>
        </tr>
      </tbody>
    </Table>
  )
}

function GatewayKeySection({ gatewayOn }: { gatewayOn: boolean }) {
  return (
    <section id="gateway" className={SECTION}>
      <h2 className="heading">Gateway key</h2>
      {!gatewayOn ? (
        <p className="small text-muted-foreground">Gateway off: there is no key to rotate.</p>
      ) : (
        <SettingsForm action={rotateWorkspaceKey} submit="Rotate key" confirm="Confirm rotate" inline>
          <p className="small text-muted-foreground">
            Issues a new consumer key at the gateway and invalidates the old one.
          </p>
        </SettingsForm>
      )}
    </section>
  )
}

function DeleteSection({ name, impact, days }: { name: string; impact: DeleteImpact; days: number }) {
  return (
    <section id="delete-workspace" className={SECTION}>
      <h2 className="heading">Delete workspace</h2>
      <p className="small text-muted-foreground">
        Archives this Workspace: its work stops, its keys are revoked and it is hidden everywhere. An Admin can restore
        it for {days} days.
      </p>
      <div>
        <DeleteWorkspace
          name={name}
          impact={impact}
          until={new Date(Date.now() + days * 86_400_000).toLocaleDateString('en-GB', {
            dateStyle: 'medium',
          })}
        />
      </div>
    </section>
  )
}

export function Component() {
  const { settings: w, archived, impact, restoreDays } = useLoaderData<typeof loader>()
  const { admin } = useMe()
  if (!w)
    return (
      <>
        <EmptyState text="You have no Workspace yet." />
        {admin && <NewWorkspace />}
        <Archived list={archived} />
      </>
    )
  return (
    <>
      <LegacyAnchors />
      <h2 className="heading">General</h2>
      <GeneralSection admin={admin} name={w.name} />
      {admin && <NewWorkspace />}
      <Archived list={archived} />
      {admin && <GatewayKeySection gatewayOn={w.gatewayOn} />}
      {impact && <DeleteSection name={w.name} impact={impact} days={restoreDays} />}
    </>
  )
}
