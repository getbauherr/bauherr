import { api, ApiError } from '../client'
import type { LoginRequest, SelectWorkspaceRequest } from '../types/requests'

const nextOf = (): string => {
  const next = new URLSearchParams(window.location.search).get('next') ?? '/'
  return next.startsWith('/') && !next.startsWith('//') ? next : '/'
}

export async function login(form: FormData): Promise<void> {
  const body: LoginRequest = { email: String(form.get('email') ?? ''), password: String(form.get('password') ?? '') }
  try {
    await api.post('/api/auth/login', body)
  } catch (error) {
    if (!(error instanceof ApiError) || (error.status !== 401 && error.status !== 429)) throw error
    const next = nextOf()
    window.location.assign(next === '/' ? '/login?error=1' : `/login?error=1&next=${encodeURIComponent(next)}`)
    return
  }
  window.location.assign(nextOf())
}

export async function logout(): Promise<void> {
  await api.post('/api/auth/logout')
  window.location.assign('/login')
}

export async function selectWorkspace(slug: string): Promise<void> {
  const body: SelectWorkspaceRequest = { slug }
  await api.post('/api/workspace/select', body)
  window.location.assign('/')
}
