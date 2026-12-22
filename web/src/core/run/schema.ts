import { z } from 'zod'
import { DOCUMENT_SCOPES } from '../memory'
import { type RunStep } from './steps'

export const contextSchema = z.object({
  similar: z.array(z.number().int()),
  memory: z.array(z.object({ scope: z.enum(DOCUMENT_SCOPES), text: z.string() })).optional(),
  agentsFile: z.object({ given: z.boolean(), cut: z.boolean() }),
})

export type StoredContext = z.infer<typeof contextSchema>

export type { RunStep }
