import { api } from '../client'
import { navigateTo, revalidate } from '../navigate'
import type { FormState, RepositoryNames } from '../types/results'

type Action = (prev: FormState, fd: FormData) => Promise<FormState>

const REPEATED = new Set(['workspaces', 'products', 'riskAreas'])

const bodyOf = (fd: FormData, skip?: string): Record<string, string | string[]> => {
  const body: Record<string, string | string[]> = {}
  for (const key of new Set(fd.keys())) {
    if (key === skip) continue
    const values = fd.getAll(key).filter((value) => typeof value === 'string')
    body[key] = REPEATED.has(key) ? values : (values[0] ?? '')
  }
  return body
}

const settle = async (state: FormState, always: boolean): Promise<FormState> => {
  if (state.redirect) await navigateTo(state.redirect)
  else if (state.saved || always) await revalidate()
  return state
}

const form =
  (path: string): Action =>
  async (_prev, fd) =>
    settle(await api.post<FormState>(path, bodyOf(fd)), false)

const byId =
  (path: (id: string) => string, always = false): Action =>
  async (_prev, fd) =>
    settle(await api.post<FormState>(path(String(fd.get('id'))), bodyOf(fd, 'id')), always)

const person = (tail: string): Action => byId((id) => `/api/settings/people/${id}${tail}`)
const product = (tail: string, always = false): Action =>
  byId((id) => `/api/settings/products/${id}/${tail}`, always)
const connection = (tail: string): Action => byId((id) => `/api/settings/connections/${id}/${tail}`)

export const saveOwnLogin = form('/api/settings/profile/login')
export const mintOwnAgentKey = form('/api/settings/agent-keys')
export const revokeOwnAgentKey = byId((id) => `/api/settings/agent-keys/${id}/revoke`)
export const rotateOwnKey = form('/api/settings/api-key/rotate')
export const revokeOwnKey = form('/api/settings/api-key/revoke')
export const saveGeneral = form('/api/settings/workspace/general')
export const saveModels = form('/api/settings/workspace/models')
export const rotateWorkspaceKey = form('/api/settings/workspace/key/rotate')
export const deleteWorkspace = form('/api/settings/workspace/delete')
export const createWorkspace = form('/api/settings/workspaces')
export const restoreWorkspaceAction = byId((id) => `/api/settings/workspaces/${id}/restore`)
export const updatePricesNow = form('/api/settings/prices/refresh')
export const saveConnection = form('/api/settings/connections')
export const verifyConnection = connection('verify')
export const createWebhookSecret = connection('webhook-secret')
export const createBauherr = form('/api/settings/people/bauherren')
export const createProductOwner = form('/api/settings/people/product-owners')
export const saveBauherr = person('')
export const saveAssignment = person('/assignment')
export const changeRole = person('/role')
export const unlockBauherr = person('/unlock')
export const createProductWithRepo = form('/api/settings/products')
export const addRepository = product('repositories')
export const savePathSets = product('path-sets')
export const setProductState = product('state')
export const saveExecutor = product('executor')
export const saveReleaseMode = product('release-mode')
export const saveIntake = product('intake')
export const saveGates = product('gates')
export const saveProof = product('proof')
export const copyForgeChecks = product('forge-checks/copy')
export const saveReadinessFix = product('readiness/fix')
export const checkReadinessNow = product('readiness/check', true)
export const makeReadinessTicket = product('readiness/ticket')
export const saveAlerts = product('alerts')
export const createAlertSecret = product('alerts/secret')
export const removeDoc = form('/api/settings/remove')

export async function repositoriesOf(connectionId: number): Promise<RepositoryNames> {
  return api.get(`/api/settings/connections/${connectionId}/repositories`)
}
