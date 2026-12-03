import { handOver, type NewComment } from '../requests/handover'
import type { SubmitDeps } from '../submit'
import { heartbeat } from './leases'
import type { Run } from './schema'
import type { CriteriaChecks, StepValue } from './steps'

export const beat = async (
  deps: SubmitDeps,
  runId: number,
  token: string,
  input: { step?: StepValue; criteria?: CriteriaChecks } = {},
): Promise<{ run: Run; newComments: NewComment[] }> => {
  const run = await heartbeat(deps.payload, runId, token, { now: deps.now, ...input })
  return { run, newComments: await handOver(deps.payload, run.recordId, run.id) }
}
