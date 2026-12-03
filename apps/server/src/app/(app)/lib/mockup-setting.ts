import type { Payload } from 'payload'
import { z } from 'zod'

const workspaceRow = z.looseObject({ modelByTier: z.record(z.string(), z.string()).nullish() })
const connectionRow = z.looseObject({
  slug: z.string().nullish(),
  config: z.looseObject({ writesMockups: z.string().optional() }).nullish(),
})

export const writesMockups = async (payload: Payload, workspace: number): Promise<boolean> => {
  const found = await payload.findByID({ collection: 'workspaces', id: workspace, depth: 0, overrideAccess: true })
  const standard = workspaceRow.parse(found).modelByTier?.standard
  const connections = await payload.find({
    collection: 'connections',
    where: { workspace: { equals: workspace }, kind: { equals: 'llm-provider' } },
    sort: 'id',
    depth: 0,
    pagination: false,
    overrideAccess: true,
  })
  const rows = connections.docs.map((doc) => connectionRow.parse(doc))
  const named = standard?.includes('/') ? standard.split('/')[0] : undefined
  const chosen = rows.find((row) => row.slug === named) ?? rows[0]
  return chosen?.config?.writesMockups !== '0'
}
