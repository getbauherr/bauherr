import { z } from 'zod'

export const lastCheckSchema = z.object({ at: z.string(), error: z.string().nullable() })

export type LastCheck = z.infer<typeof lastCheckSchema>
