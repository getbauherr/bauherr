import { createContext, type LoaderFunctionArgs, type MiddlewareFunction } from 'react-router'
import { api, NotFound } from './client'
import type { Me } from './types/pages'

export const meContext = createContext<Me>()

export const loadMe: MiddlewareFunction = async ({ context }) => {
  context.set(meContext, await api.get<Me>('/api/me'))
}

type Args = Pick<LoaderFunctionArgs, 'context'>

export const meOf = ({ context }: Args): Me => context.get(meContext)

export const adminOf = (args: Args): Me => {
  const me = meOf(args)
  if (!me.admin) throw new NotFound()
  return me
}

export const queryOf = (request: Request, ...keys: string[]): Record<string, string | undefined> => {
  const params = new URL(request.url).searchParams
  return Object.fromEntries(keys.map((key) => [key, params.get(key) ?? undefined]))
}

export const idOf = (raw: string | undefined): number | null => {
  const id = Number(raw)
  return Number.isInteger(id) && id > 0 ? id : null
}

export const orNull = (error: unknown): null => {
  if (error instanceof NotFound) return null
  throw error
}
