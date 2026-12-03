import { runEffects } from '../effects'
import type { AdvanceDeps } from '../engine'
import { fold } from '../fold'
import { readEvents } from '../record/store'

export const mirrorRefined = async (deps: AdvanceDeps, recordId: number): Promise<void> => {
  if (!fold(await readEvents(deps.payload, recordId)).returned) return
  await runEffects(deps, recordId, [{ kind: 'status' }])
}
