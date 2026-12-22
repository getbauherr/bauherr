'use client'
import Link from '@/components/Link'
import { Check, ChevronsUpDown, Plus, Settings } from './icons'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from './ui/dropdown-menu'
import { SidebarMenuButton, useSidebar } from './ui/sidebar'

const mark = (name: string) => (
  <span
    data-mark={name.slice(0, 2).toUpperCase()}
    className={
      'grid size-8 shrink-0 place-items-center rounded-md bg-secondary text-xs/4 ' +
      'font-medium after:content-[attr(data-mark)] group-data-[collapsible=icon]:size-7'
    }
    aria-hidden
  />
)

function WorkspaceItems({
  workspaces,
  current,
  selectWorkspace,
}: {
  workspaces: { slug: string; name: string }[]
  current?: string
  selectWorkspace: (slug: string) => Promise<void>
}) {
  return (
    <>
      {workspaces.map((w) => (
        <form key={w.slug} action={selectWorkspace.bind(null, w.slug)}>
          <DropdownMenuItem
            aria-current={w.slug === current}
            onSelect={(e) => {
              e.preventDefault()
              if (e.target instanceof Element) e.target.closest('form')?.requestSubmit()
            }}
          >
            {w.name}
            {w.slug === current && <Check />}
          </DropdownMenuItem>
        </form>
      ))}
    </>
  )
}

function AdminItems() {
  return (
    <>
      <DropdownMenuSeparator />
      <DropdownMenuItem asChild>
        <Link href="/settings/workspace">
          <Settings />
          Workspace settings
        </Link>
      </DropdownMenuItem>
      <DropdownMenuItem asChild>
        <Link href="/settings/workspace#new-workspace">
          <Plus />
          New Workspace
        </Link>
      </DropdownMenuItem>
    </>
  )
}

export function WorkspaceSwitcher({
  workspaces,
  current,
  admin,
  selectWorkspace,
}: {
  workspaces: { slug: string; name: string }[]
  current?: string
  admin: boolean
  selectWorkspace: (slug: string) => Promise<void>
}) {
  const { isMobile } = useSidebar()
  const name = workspaces.find((w) => w.slug === current)?.name ?? 'No Workspace'
  if (workspaces.length < 2 && !admin) {
    return (
      <div
        data-testid="workspace-name"
        className="flex h-12 items-center gap-2 overflow-hidden rounded-md p-2 group-data-[collapsible=icon]:p-0"
        title={name}
      >
        {mark(name)}
        <span className="min-w-0 flex-1 truncate group-data-[collapsible=icon]:hidden">{name}</span>
      </div>
    )
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <SidebarMenuButton size="lg" tooltip={name} aria-label={`Workspace ${name}`} data-testid="workspace-switcher">
          {mark(name)}
          <span className="min-w-0 flex-1 truncate">{name}</span>
          <ChevronsUpDown className="group-data-[collapsible=icon]:hidden" />
        </SidebarMenuButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent side={isMobile ? 'bottom' : 'right'} align="start" className="w-64">
        <DropdownMenuLabel>Workspace</DropdownMenuLabel>
        <DropdownMenuSeparator />
        <WorkspaceItems workspaces={workspaces} current={current} selectWorkspace={selectWorkspace} />
        {admin && <AdminItems />}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
