import { z } from 'zod'
export type { LastCheck } from '@/api/generated/LastCheck'

export const lastCheckSchema = z.object({ at: z.string(), error: z.string().nullable() })
