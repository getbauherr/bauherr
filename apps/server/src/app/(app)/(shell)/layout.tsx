import { cookies } from 'next/headers'
import type { ReactNode } from 'react'
import { isProductOwner } from '../../../lib/people'
import { noAgentConnected } from '../../../core/views/holds'
import { waitingOnOwner } from '../../../core/views/owner'
import { AppShell } from '../components/AppShell'
import { SIDEBAR_COOKIE } from '../components/ui/sidebar-cookie'
import { logout, selectWorkspace } from '../lib/actions'
import { currentPersonWorkspace, payloadClient } from '../lib/session'
import { appVersion } from '../lib/version'

export default async function Layout({ children }: { children: ReactNode }) {
  const { user, workspaces, workspace } = await currentPersonWorkspace()
  const counted = workspace && !isProductOwner(user)
  const payload = counted ? await payloadClient() : null
  const waitingOnYou = counted && payload ? await waitingOnOwner(payload, workspace.id) : 0
  const holds =
    counted && payload ? await noAgentConnected(payload, { workspace: workspace.id, now: new Date() }) : null
  return (
    <AppShell
      defaultOpen={(await cookies()).get(SIDEBAR_COOKIE)?.value !== 'false'}
      email={user.email}
      admin={user.role === 'admin'}
      productOwner={isProductOwner(user)}
      waitingOnYou={waitingOnYou}
      workspaces={isProductOwner(user) ? [] : workspaces.map(({ slug, name }) => ({ slug, name }))}
      current={workspace?.slug}
      version={appVersion()}
      holds={holds}
      logout={logout}
      selectWorkspace={selectWorkspace}
    >
      {children}
    </AppShell>
  )
}
