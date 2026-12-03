import { ModelNotConnected, type RetroModel } from '../../../core/retro/model'

type Facts = {
  brief: { criteria: { id: string; text: string }[]; plan: unknown[]; mockup?: string }
  decisions: { id: string; question: string; answer: string | null }[]
}

const SHOT = { kind: 'screenshot', how: 'Screenshot' }
const MANUAL = { kind: 'manual', how: 'Try a bad file' }
const FACTS = 'Ticket facts:\n'
const GRILL = 'Where should the export file live'
const FAIL_ONCE = /FAIL_ONCE/
const NOT_CONNECTED = /NOT_CONNECTED/
const QUESTION = 'My question, not an answer'
const failed = new Set<string>()

const factsOf = (system: string): Facts => JSON.parse(system.slice(system.indexOf(FACTS) + FACTS.length)) as Facts

const reply = (body: object): Promise<string> => Promise.resolve(JSON.stringify(body))

const SETTLED = { reply: 'Noted. Nothing else to ask.', status: 'done', topics: [], refs: [], patch: {} }

const NEXT = {
  ref: 'risk',
  why: 'Risk calls this a two-way door, so a setting is optional.',
  question: 'Ship to everyone at once, or behind a setting?',
  options: [
    { label: 'Ship at once', detail: 'Revert the commit if something is wrong.' },
    { label: 'Behind a setting', detail: 'An extra switch to build and later remove.' },
  ],
  recommended: 1,
}

const pinReply = (facts: Facts) => ({
  reply: 'Updated the mockup: a line under the progress bar names the address.',
  status: facts.decisions.some((decision) => decision.answer === null) ? 'ask' : 'done',
  topics: [],
  refs: ['mockups'],
  patch: {
    ...(facts.brief.mockup
      ? { mockup: facts.brief.mockup.replace('</body>', '<p id="address">Link goes to you@example.com</p></body>') }
      : {}),
    criteria: { add: [{ text: 'The progress page names the address.', verify: SHOT }] },
  },
  ...(facts.decisions.some((decision) => decision.answer === null) ? { next: NEXT } : {}),
})

const questionReply = () => ({
  reply: 'The executor step is the stage where a session carries out the plan and opens the pull request.',
  status: 'ask',
  topics: ['scope', 'rollout'],
  refs: [],
  patch: {},
  next: NEXT,
})

const answerReply = (facts: Facts, said: string) => {
  const answered = facts.decisions.filter((decision) => decision.answer !== null).length
  const last = facts.brief.criteria.at(-1)
  const done = answered >= 3
  return {
    reply: `Noted: ${said}. Adjusted the Brief to match.`,
    status: done ? 'done' : 'ask',
    topics: done ? [] : ['scope', 'rollout'],
    refs: [],
    patch:
      answered === 1 && last
        ? {
            criteria: {
              change: [{ id: last.id, text: `${last.text.replace(/\.$/, '')}, and the page says where it is stored.` }],
              add: [{ text: 'A failed export tells the owner why.', verify: MANUAL }],
            },
          }
        : answered === 2
          ? { outOfScope: { add: ['Anything the owner did not ask for.'] } }
          : { plan: { remove: facts.brief.plan.length > 1 ? [1] : [] } },
    ...(done ? {} : { next: NEXT }),
  }
}

export const fakeRefineModel: RetroModel = (_workspace, system, turns) => {
  const said = turns.at(-1)?.content ?? ''
  if (NOT_CONNECTED.test(said)) return Promise.reject(new ModelNotConnected('The model gateway is not set up.'))
  if (FAIL_ONCE.test(said) && !failed.has(said)) {
    failed.add(said)
    return Promise.reject(new Error('The fake model is broken.'))
  }
  const facts = factsOf(system)
  if (!facts.decisions.some((decision) => decision.question.startsWith(GRILL))) return reply(SETTLED)
  if (said.startsWith(QUESTION)) return reply(questionReply())
  if (said.startsWith('Comment on mockup pin')) return reply(pinReply(facts))
  return reply(answerReply(facts, said.replace(/^My answer to question \S+: /, '')))
}
