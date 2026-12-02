import type { Payload } from 'payload'
import type { RefineDeps } from '../../../core/refine/turn'
import { assertFakeAllowed } from '../../../lib/fake-guard'
import { writesMockups } from './mockup-setting'
import { gatewayModel } from './retro-model'

assertFakeAllowed('BAUHERR_E2E_FAKE_FORGE')
const fake = process.env.BAUHERR_E2E_FAKE_FORGE === '1'

export const refineDeps = async (payload: Payload): Promise<RefineDeps> => ({
  model: fake ? (await import('./fake-refine-model')).fakeRefineModel : gatewayModel(payload),
  writesMockups: (workspace) => writesMockups(payload, workspace),
})
