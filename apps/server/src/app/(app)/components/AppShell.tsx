import type { ReactNode } from 'react'
import type { NoAgentHold } from '../../../core/views/holds'
import { AppFooter } from './AppFooter'
import { AppSidebar } from './AppSidebar'
import { AutoRefresh } from './AutoRefresh'
import { ConnectBar } from './connect/ConnectBar'
import { mainItems } from './nav-items'
import { SESSION_TABLES } from '../lib/change-tables'
import { PageTitleProvider } from './PageTitle'
import { ShellHeader } from './ShellHeader'
import { SidebarProvider } from './ui/sidebar'

type Props = Parameters<typeof AppSidebar>[0] & {
  defaultOpen: boolean
  version: string
  holds: NoAgentHold[] | null
  children: ReactNode
}

export function AppShell({ defaultOpen, version, holds, children, ...sidebar }: Props) {
  return (
    <>
      <a
        href="#main"
        className={
          'sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-[60] ' +
          'focus:rounded-md focus:border focus:border-border focus:bg-card focus:px-3 ' +
          'focus:py-2'
        }
      >
        Skip to content
      </a>
      {holds && <ConnectBar holds={holds} />}
      {holds && <AutoRefresh tables={SESSION_TABLES} />}
      <SidebarProvider defaultOpen={defaultOpen} className="min-h-[calc(100svh-var(--hold-bar-height,0px))]">
        <PageTitleProvider>
          <AppSidebar {...sidebar} />
          <div className="group/col flex min-w-0 flex-1 flex-col">
            <ShellHeader
              items={mainItems(sidebar.productOwner).map(({ href, label }) => ({ href, label }))}
              admin={sidebar.admin}
              productOwner={sidebar.productOwner}
              logout={sidebar.logout}
            />
            <main id="main" tabIndex={-1} className="flex flex-col gap-6 p-8 outline-none max-sm:p-4">
              {children}
            </main>
            <AppFooter version={version} />
          </div>
        </PageTitleProvider>
      </SidebarProvider>
    </>
  )
}
