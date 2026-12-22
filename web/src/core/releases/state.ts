import { z } from 'zod'

export const releaseStateSchema = z.object({
  production: z.object({ sha: z.string(), tag: z.string().nullable() }).nullable(),
  staging: z.object({ sha: z.string(), checks: z.enum(['passing', 'failing', 'running', 'none']) }).nullable(),
  versions: z.array(
    z.object({ tag: z.string(), at: z.string().nullable(), notes: z.string(), url: z.string().nullable() }),
  ),
  olderAt: z.string().nullable().default(null),
})

export type ReleaseState = z.infer<typeof releaseStateSchema>
