import { afterEach, describe, expect, it, spyOn } from 'bun:test'
import { createBauherr, saveBauherr } from '@/api/actions/settings'
import { api, ApiError, NotFound } from '@/api/client'
import { stubGlobal, unstubAllGlobals } from './helpers/stubs'

type Call = { url: string; init: RequestInit | undefined }

const answer = (response: () => Response) => {
  const calls: Call[] = []
  stubGlobal('fetch', async (url: string, init?: RequestInit) => {
    calls.push({ url, init })
    return response()
  })
  return calls
}

const formOf = (fields: [string, string][]): FormData => {
  const form = new FormData()
  for (const [key, value] of fields) form.append(key, value)
  return form
}

afterEach(unstubAllGlobals)

describe('the API client', () => {
  it('sends a query and returns the JSON body', async () => {
    const calls = answer(() => Response.json({ v: 3 }))
    expect(await api.get<{ v: number }>('/api/changes', { tables: 'records', skipped: undefined })).toEqual({ v: 3 })
    expect(calls[0]?.url).toBe('/api/changes?tables=records')
  })

  it('posts JSON, so the server accepts the unsafe method', async () => {
    const calls = answer(() => new Response(null, { status: 204 }))
    expect(await api.post('/api/auth/logout')).toBeUndefined()
    expect(calls[0]?.init?.method).toBe('POST')
    expect(new Headers(calls[0]?.init?.headers).get('Content-Type')).toBe('application/json')
    expect(calls[0]?.init?.body).toBe('{}')
  })

  it('lets a small post outlive the page, so a decision sent while leaving arrives', async () => {
    const calls = answer(() => Response.json({}))
    await api.post('/api/tickets/9/decide', { choice: 'approve' })
    await api.post('/api/memory/document', { text: 'x'.repeat(20_000) })
    expect(calls.map((call) => call.init?.keepalive)).toEqual([true, false])
  })

  it('turns a 404 into NotFound and another failure into the sentence of the server', async () => {
    answer(() => Response.json({ error: 'Not found' }, { status: 404 }))
    expect(api.get('/api/tickets/9')).rejects.toBeInstanceOf(NotFound)
    answer(() => Response.json({ error: 'The model did not answer.' }, { status: 502 }))
    expect(api.post('/api/releases/1/notes/write')).rejects.toEqual(new ApiError(502, 'The model did not answer.'))
  })

  it('goes to the login page with the way back on a 401', async () => {
    const assign = spyOn(window.location, 'assign').mockImplementation(() => {})
    window.history.pushState(null, '', '/tickets/9?stage=brief')
    answer(() => Response.json({ error: 'Sign in first.' }, { status: 401 }))
    void api.get('/api/tickets/9')
    await new Promise((resolve) => setTimeout(resolve, 0))
    window.history.pushState(null, '', '/')
    expect(assign).toHaveBeenCalledWith('/login?next=%2Ftickets%2F9%3Fstage%3Dbrief')
    assign.mockRestore()
  })

  it('goes to the bare login page from the start page', async () => {
    const assign = spyOn(window.location, 'assign').mockImplementation(() => {})
    answer(() => Response.json({ error: 'Sign in first.' }, { status: 401 }))
    void api.get('/api/me')
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(assign).toHaveBeenCalledWith('/login')
    assign.mockRestore()
  })
})

describe('a settings form', () => {
  it('posts its fields as JSON with a repeated field as a list', async () => {
    const calls = answer(() => Response.json({ saved: true }))
    const form = formOf([['email', 'jo@example.com'], ['role', 'bauherr'], ['workspaces', '1'], ['workspaces', '2']])
    expect(await createBauherr({}, form)).toEqual({ saved: true })
    expect(calls[0]?.url).toBe('/api/settings/people/bauherren')
    expect(JSON.parse(String(calls[0]?.init?.body))).toEqual({
      email: 'jo@example.com',
      role: 'bauherr',
      workspaces: ['1', '2'],
    })
  })

  it('moves the id of the row into the path', async () => {
    const calls = answer(() => Response.json({ error: 'No such login on the forge.' }))
    expect(await saveBauherr({}, formOf([['id', '7'], ['githubLogin', 'jo']]))).toEqual({
      error: 'No such login on the forge.',
    })
    expect(calls[0]?.url).toBe('/api/settings/people/7')
    expect(JSON.parse(String(calls[0]?.init?.body))).toEqual({ githubLogin: 'jo' })
  })
})
