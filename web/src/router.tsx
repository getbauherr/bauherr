import { Outlet, redirect, type RouteObject } from 'react-router'
import { loadMe } from './api/session'
import { AdminOnly } from './components/AdminOnly'
import { BauherrOnly } from './components/BauherrOnly'
import { NotFoundPage, RouteError } from './routes/error'
import { Component as Shell, loader as shellLoader } from './routes/shell'

const bauherr: RouteObject[] = [
  { path: 'inbox', lazy: () => import('./routes/inbox/page') },
  { path: 'conversations', lazy: () => import('./routes/conversations/page') },
  { path: 'conversations/:id', lazy: () => import('./routes/conversations/[id]/page') },
  { path: 'insights', lazy: () => import('./routes/insights/page') },
  { path: 'memory', lazy: () => import('./routes/memory/page') },
  { path: 'memory/retro', lazy: () => import('./routes/memory/retro/page') },
  { path: 'memory/retro/:id', lazy: () => import('./routes/memory/retro/[id]/page') },
  { path: 'memory/retro/:id/outcome', lazy: () => import('./routes/memory/retro/[id]/outcome/page') },
  { path: 'releases', lazy: () => import('./routes/releases/page') },
  { path: 'runs/:id', lazy: () => import('./routes/runs/[id]/page') },
  { path: 'tickets/:id', lazy: () => import('./routes/tickets/[id]/page') },
]

const admin: RouteObject[] = [
  { path: 'audit', lazy: () => import('./routes/settings/audit/page') },
  { path: 'connections', lazy: () => import('./routes/settings/connections/page') },
  { path: 'health', lazy: () => import('./routes/settings/health/page') },
  { path: 'models', lazy: () => import('./routes/settings/models/page') },
]

const settings: RouteObject[] = [
  { index: true, loader: () => redirect('/settings/profile') },
  { path: 'profile', lazy: () => import('./routes/settings/profile/page') },
  { path: 'api-key', lazy: () => import('./routes/settings/api-key/page') },
  { path: 'bauherren', lazy: () => import('./routes/settings/bauherren/page') },
  { path: 'products', lazy: () => import('./routes/settings/products/page') },
  { path: 'products/new', lazy: () => import('./routes/settings/products/new/page') },
  { path: 'products/:id', lazy: () => import('./routes/settings/products/[id]/page') },
  { path: 'products/:id/connect', lazy: () => import('./routes/settings/products/[id]/connect/page') },
  { path: 'workspace', lazy: () => import('./routes/settings/workspace/page') },
  {
    element: (
      <AdminOnly>
        <Outlet />
      </AdminOnly>
    ),
    children: admin,
  },
]

const pages: RouteObject[] = [
  { index: true, lazy: () => import('./routes/page') },
  { path: 'requests', lazy: () => import('./routes/requests/page') },
  { path: 'requests/new', lazy: () => import('./routes/requests/new/page') },
  { path: 'requests/:id', lazy: () => import('./routes/requests/[id]/page') },
  {
    element: (
      <BauherrOnly>
        <Outlet />
      </BauherrOnly>
    ),
    children: bauherr,
  },
  { path: 'settings', lazy: () => import('./routes/settings/layout'), children: settings },
  { path: '*', element: <NotFoundPage /> },
]

export const routes: RouteObject[] = [
  { path: '/login', lazy: () => import('./routes/login/page'), errorElement: <RouteError /> },
  {
    id: 'root',
    path: '/',
    middleware: [loadMe],
    loader: shellLoader,
    Component: Shell,
    errorElement: <RouteError />,
    HydrateFallback: () => null,
    children: [{ errorElement: <RouteError />, children: pages }],
  },
]
