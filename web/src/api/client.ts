export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message)
  }
}

export class NotFound extends ApiError {
  constructor() {
    super(404, 'Not found')
  }
}

type Query = Record<string, string | number | boolean | null | undefined>

const toLogin = (): Promise<never> => {
  const next = `${window.location.pathname}${window.location.search}`
  window.location.assign(next === '/' ? '/login' : `/login?next=${encodeURIComponent(next)}`)
  return new Promise<never>(() => {})
}

const urlOf = (path: string, query: Query = {}): string => {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(query)) if (value != null) params.set(key, String(value))
  const search = params.toString()
  return search ? `${path}?${search}` : path
}

const sentenceOf = (body: unknown, status: number): string =>
  typeof body === 'object' && body !== null && 'error' in body && typeof body.error === 'string'
    ? body.error
    : `The factory refused the request (${status}).`

const parsed = async <T>(res: Response): Promise<T> => {
  if (res.status === 401 && window.location.pathname !== '/login') return toLogin()
  if (res.status === 404) throw new NotFound()
  if (!res.ok) throw new ApiError(res.status, sentenceOf(await res.json().catch(() => null), res.status))
  return res.status === 204 ? (undefined as T) : ((await res.json()) as T)
}

const base = { credentials: 'same-origin', cache: 'no-store' } as const

const KEEPALIVE_MAX = 16 * 1024

export const api = {
  get: async <T>(path: string, query?: Query, signal?: AbortSignal): Promise<T> =>
    parsed<T>(await fetch(urlOf(path, query), { ...base, signal })),
  post: async <T>(path: string, body: unknown = {}): Promise<T> => {
    const text = JSON.stringify(body)
    return parsed<T>(
      await fetch(path, {
        ...base,
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: text,
        keepalive: text.length <= KEEPALIVE_MAX,
      }),
    )
  },
  upload: async <T>(path: string, file: File): Promise<T> =>
    parsed<T>(
      await fetch(path, {
        ...base,
        method: 'POST',
        headers: { 'Content-Type': file.type, 'X-File-Name': encodeURIComponent(file.name) },
        body: file,
      }),
    ),
}
