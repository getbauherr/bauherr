import { cleanup, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it } from 'bun:test'
import { createMemoryRouter, RouterProvider } from 'react-router'
import type { Me } from '@/api/types/pages'
import { routes } from '@/router'
import { stubGlobal, unstubAllGlobals } from './helpers/stubs'

const bauherr: Me = {
  id: 1,
  email: 'jo@example.com',
  role: 'bauherr',
  admin: false,
  productOwner: false,
  githubLogin: null,
  workspaces: [{ id: 1, slug: 'acme', name: 'Acme' }],
  current: { id: 1, slug: 'acme', name: 'Acme' },
  waitingOnYou: 0,
  holds: null,
  version: 'dev',
  publicUrl: 'http://localhost:3000',
}

const owner: Me = { ...bauherr, role: 'product-owner', productOwner: true, workspaces: [] }

const noProduct = { products: [], product: null, show: 'open', counts: null, list: [], cursor: null, staff: false }

const open = async (path: string, me: Me, answers: Record<string, unknown> = {}) => {
  const asked: string[] = []
  const bodies: Record<string, unknown> = { '/api/me': me, '/api/refs': { byId: {}, byMention: {} }, ...answers }
  stubGlobal('fetch', async (url: string) => {
    const { pathname } = new URL(url, 'http://localhost:3000')
    asked.push(pathname)
    return pathname in bodies ? Response.json(bodies[pathname]) : Response.json({ error: 'Not found' }, { status: 404 })
  })
  const router = createMemoryRouter(routes, { initialEntries: [path] })
  render(createElement(RouterProvider, { router }))
  return { router, asked }
}

afterEach(() => {
  cleanup()
  unstubAllGlobals()
})

describe('the route table', () => {
  it('loads the session, the references and the page for a Bauherr', async () => {
    const { asked } = await open('/inbox', bauherr, { '/api/inbox': { you: { cards: [], total: 0, cursor: null } } })
    expect(await screen.findByText('0 wait on you')).toBeTruthy()
    const loaded = asked.filter((asked) => asked !== '/api/changes').sort()
    expect(loaded).toEqual(['/api/inbox', '/api/me', '/api/refs'])
  })

  it('sends a Product owner from the Factory to the requests', async () => {
    const { router, asked } = await open('/', owner, { '/api/requests': noProduct })
    expect(await screen.findByText(/Nobody has given you a Product yet/)).toBeTruthy()
    expect(router.state.location.pathname).toBe('/requests')
    expect(asked).not.toContain('/api/board')
    expect(asked).not.toContain('/api/refs')
  })

  it('shows the not-found page inside the shell for a page the role may not open', async () => {
    await open('/inbox', owner)
    expect(await screen.findByText('This page does not exist.')).toBeTruthy()
    expect(screen.getByRole('link', { name: 'Skip to content' })).toBeTruthy()
  })

  it('hides the admin settings from a Bauherr without asking the server', async () => {
    const { asked } = await open('/settings/audit', bauherr)
    expect(await screen.findByText('This page does not exist.')).toBeTruthy()
    expect(asked).not.toContain('/api/settings/audit')
  })

  it('shows the empty state without a Workspace and does not ask for the page', async () => {
    const { asked } = await open('/insights', { ...bauherr, workspaces: [], current: null })
    expect(await screen.findByText('You have no Workspace yet.')).toBeTruthy()
    expect(asked).toEqual(['/api/me'])
  })
})
