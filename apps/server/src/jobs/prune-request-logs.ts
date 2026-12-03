import type { TaskConfig } from 'payload'
import { pruneRequestLogs } from '../lib/gateway-usage'
import { scheduled } from '../lib/schedule'

export const pruneRequestLogsTask: TaskConfig<{ input: Record<string, never>; output: { pruned: number } }> = {
  slug: 'prune-request-logs',
  schedule: scheduled('0 0 3 * * *'),
  retries: 0,
  handler: async () => {
    if (!process.env.GATEWAY_DATABASE_URL) return { output: { pruned: 0 } }
    return { output: { pruned: await pruneRequestLogs() } }
  },
}
