'use client'
import Link from '@/components/Link'
import { Fragment } from 'react'
import { useLocation } from 'react-router'
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from './ui/breadcrumb'
import { usePageTitle } from './PageTitle'

const settingsPage: Record<string, string> = {
  profile: 'Profile',
  workspace: 'General',
  products: 'Products',
  bauherren: 'People',
  models: 'Models & budget',
  health: 'Health',
  connections: 'Connections',
  'api-key': 'API keys',
  audit: 'Audit',
}

type Crumb = { label: string; href?: string }

const DETAIL: Record<string, string> = { tickets: 'Ticket', runs: 'Run', memory: 'Memory', requests: 'Request' }
const HOME_WORD: Record<string, string> = {
  inbox: 'Inbox',
  memory: 'Memory',
  insights: 'Insights',
  requests: 'Requests',
  releases: 'Releases',
}

const homeCrumbs = (first: string | undefined, second: string | undefined): Crumb[] => {
  const home = {
    label: HOME_WORD[first ?? ''] ?? 'Factory',
    href: first === 'memory' ? '/memory' : first === 'requests' ? '/requests' : '/',
  }
  const detail = DETAIL[first ?? '']
  return detail && second ? [home, { label: detail }] : [home]
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

export function Breadcrumbs() {
  const path = useLocation().pathname
  const title = usePageTitle()
  const [first, second, third] = path.split('/').filter(Boolean)
  const crumbs: Crumb[] = first === 'settings' ? [{ label: 'Settings' }] : homeCrumbs(first, second)
  if (first === 'settings' && second)
    crumbs.push({ label: settingsPage[second] ?? cap(second), href: third ? `/settings/${second}` : undefined })
  if (third) crumbs.push({ label: /^\d+$/.test(third) ? 'Product' : cap(third) })
  if (title && crumbs.length > 1) crumbs[crumbs.length - 1] = { label: title }
  return (
    <Breadcrumb className="min-w-0">
      <BreadcrumbList className="flex-nowrap">
        {crumbs.map(({ label, href }, i) => (
          <Fragment key={i}>
            {i > 0 && <BreadcrumbSeparator />}
            <BreadcrumbItem className={i === crumbs.length - 1 ? 'min-w-0' : 'shrink-0'}>
              {i === crumbs.length - 1 ? (
                <BreadcrumbPage className="truncate">{label}</BreadcrumbPage>
              ) : href ? (
                <BreadcrumbLink asChild>
                  <Link href={href}>{label}</Link>
                </BreadcrumbLink>
              ) : (
                <span>{label}</span>
              )}
            </BreadcrumbItem>
          </Fragment>
        ))}
      </BreadcrumbList>
    </Breadcrumb>
  )
}
