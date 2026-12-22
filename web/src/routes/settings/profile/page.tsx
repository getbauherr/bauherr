import { saveOwnLogin } from '@/api/actions/settings'
import { Field, SettingsForm } from '@/components/SettingsForm'
import { ThemePicker } from '@/components/ThemeToggle'
import { Table } from '@/components/ui/table'
import { useMe } from '@/lib/shell-context'

const ROLE: Record<string, string> = { admin: 'Admin', bauherr: 'Bauherr' }

export function Component() {
  const user = useMe()
  const { workspaces, githubLogin: login } = user
  return (
    <>
      <h2 className="heading">Profile</h2>
      <Table>
        <tbody>
          <tr>
            <th>Email</th>
            <td>{user.email}</td>
          </tr>
          <tr>
            <th>Role</th>
            <td>{ROLE[user.role]}</td>
          </tr>
          <tr>
            <th>Workspaces</th>
            <td>{workspaces.map((w) => w.name).join(', ') || <span className="text-muted-foreground">None</span>}</td>
          </tr>
        </tbody>
      </Table>
      <section className="flex flex-col gap-2">
        <h3 className="heading">Forge login</h3>
        <p className="small text-muted-foreground">
          Your GitHub or GitLab username. A label or comment you write on the forge counts as your decision only while
          it is linked here{login ? '' : ', and you have not linked one'}.
        </p>
        <SettingsForm action={saveOwnLogin}>
          <Field name="githubLogin" label="Login" example="sbuckpesch" defaultValue={login ?? ''} />
        </SettingsForm>
      </section>
      <section className="flex flex-col gap-2">
        <h3 className="heading">Theme</h3>
        <p className="small text-muted-foreground">Stored in this browser only.</p>
        <ThemePicker />
      </section>
    </>
  )
}
