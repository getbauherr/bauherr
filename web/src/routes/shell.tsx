import type { ReactNode } from 'react'
import {
  matchPath,
  Outlet,
  ScrollRestoration,
  useLoaderData,
  useLocation,
  useNavigation,
  type LoaderFunctionArgs,
} from 'react-router'
import { logout, selectWorkspace } from '@/api/actions/auth'
import { api } from '@/api/client'
import { meOf } from '@/api/session'
import type { TicketRefsView } from '@/api/types/pages'
import { AppShell } from '@/components/AppShell'
import { GroupsSkeleton, PageSkeleton, TicketSkeleton } from '@/components/skeletons'
import { SIDEBAR_COOKIE } from '@/components/ui/sidebar-cookie'
import { MeContext, NO_REFS, TicketRefsContext } from '@/lib/shell-context'

export async function loader(args: LoaderFunctionArgs) {
  const me = meOf(args)
  const refs = me.current && !me.productOwner ? await api.get<TicketRefsView>('/api/refs') : NO_REFS
  return { me, refs }
}

type Skeletons = [pattern: string, skeleton: ReactNode][]

const SHELL_SKELETONS: Skeletons = [
  [
    '/inbox',
    <>
      <h1 className="sr-only">Inbox</h1>
      <GroupsSkeleton />
    </>,
  ],
  ['/requests/new', null],
  ...['/tickets/:id', '/runs/:id', '/requests/:id'].map((pattern): Skeletons[number] => [pattern, <TicketSkeleton />]),
  ...['/conversations/*', '/insights', '/memory', '/releases'].map(
    (pattern): Skeletons[number] => [pattern, <PageSkeleton />],
  ),
]

export const SETTINGS_SKELETONS: Skeletons = [
  'api-key',
  'audit',
  'bauherren',
  'connections',
  'health',
  'models',
  'products/new',
  'profile',
  'workspace',
].map((page) => [`/settings/${page}`, <PageSkeleton />])

export function PendingOutlet({ skeletons }: { skeletons: Skeletons }) {
  const next = useNavigation().location?.pathname
  const here = useLocation().pathname
  const hit = next && next !== here ? skeletons.find(([pattern]) => matchPath(pattern, next)) : undefined
  return hit?.[1] ?? <Outlet />
}

export function Component() {
  const { me, refs } = useLoaderData<typeof loader>()
  return (
    <MeContext value={me}>
      <TicketRefsContext value={refs}>
        <AppShell
          defaultOpen={!document.cookie.includes(`${SIDEBAR_COOKIE}=false`)}
          email={me.email}
          admin={me.admin}
          productOwner={me.productOwner}
          waitingOnYou={me.waitingOnYou}
          workspaces={me.workspaces.map(({ slug, name }) => ({ slug, name }))}
          current={me.current?.slug}
          version={me.version}
          holds={me.holds}
          logout={logout}
          selectWorkspace={selectWorkspace}
        >
          <PendingOutlet skeletons={SHELL_SKELETONS} />
        </AppShell>
        <ScrollRestoration />
      </TicketRefsContext>
    </MeContext>
  )
}
