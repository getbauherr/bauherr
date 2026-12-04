import { askOwner, parkOnNeed } from '../../src/core/ask'
import type { Suggestion } from '../../src/core/events'
import { claim } from '../../src/core/run/leases'
import { setRank } from '../../src/core/record/store'
import type { Engine } from './harness'
import { QUESTION } from './question-text'
import { claimed } from './run-seed'
import { patch, toBrief, workOn } from './scenario'

export const questionTicket = async (e: Engine, id: number, text = QUESTION) => {
  const { run, token } = await claimed(e, id)
  return askOwner(run.id, token, { text, options: ['Disk', 'Object storage'] }, e.deps())
}

export const parkedTicket = async (e: Engine) => {
  const id = await toBrief(e, false)
  await claimed(e, id).then(({ run, token }) => parkOnNeed(run.id, token, 'AWS Connection', e.deps()))
  return id
}

export const verifyQuestionTicket = async (e: Engine, pr: number): Promise<number> => {
  const id = await toBrief(e, false)
  await patch(e, id, pr)
  await workOn(e, id, 'reviewer', { patchId: `p${pr}`, headSha: `h${pr}` })
  await setRank(e.db.payload, id, -1000)
  const claimed = await claim(e.db.payload, { workspace: e.db.workspace, role: 'verifier', by: 'x', now: e.clock.now })
  await setRank(e.db.payload, id, 0)
  if (!claimed) throw new Error('no verifier run queued')
  const suggestion: Suggestion = { choice: 'drop-criteria', criteria: ['c2', 'c3'] }
  const question = { text: 'Should the progress criteria stay?', options: ['Keep them', 'Not sure'], suggestion }
  await askOwner(claimed.run.id, claimed.token, question, e.deps())
  return id
}
