import { z } from 'zod'
import { askOwner } from '../../ask'
import { DecisionError } from '../../decide'
import { suggestionSchema } from '../../events'
import { OptionRefused } from '../errors'
import { defineTool, leaseToken, ownRun, runId } from './tool'

const TICKET_VERB = '(?:discard|clos|park|archiv)\\w*'
const STAGE_MOVES = [
  /\bback to (?:the )?brief\b/i,
  /\bsend(?:s|ing)?\b(?:\s+\w+){0,2}\s+back\s+to\s+(?:the\s+)?(?:brief|build|verify|review|intake)\b/i,
  new RegExp(`\\b${TICKET_VERB}\\b(?:\\s+\\w+){0,2}\\s+(?:ticket|issue|brief)\\b`, 'i'),
  new RegExp(`^\\s*${TICKET_VERB}\\s*(?::|-|$)`, 'i'),
]

const refuseStageMoves = (options: string[]): void => {
  const offending = options.find((option) => STAGE_MOVES.some((move) => move.test(option)))
  if (offending) {
    throw new OptionRefused(
      `Option "${offending}" promises a move an answer cannot make: Back to Brief is already on the card. ` +
        'Write options as answers for your next run.',
    )
  }
}

const TICKET_REF =
  '(?:#\\d+|(?:ticket|issue|pr|pull\\s+request)\\s+#?\\d+|' +
  '(?!(?:19|20)\\d\\d\\b)\\d{3,}\\b' +
  '(?!\\s+(?:more|ms|milliseconds?|seconds?|minutes?|hours?|days?|weeks?|months?|years?|' +
  'rounds?|times?|runs?|attempts?|retries)\\b))'

const WAIT_FOR_TICKET = new RegExp(
  '\\b(?:wait(?:s|ing)?|hold(?:s|ing)?|pause|blocked)\\b(?:\\s+\\w+){0,3}?' +
    '\\s+(?:for|on|until|by)\\s+' + TICKET_REF + '|' +
    '\\b(?:start|begin|resume|continue|build)\\b[^.]*?\\bafter\\s+' + TICKET_REF,
  'i',
)

const refuseWaiting = (options: string[]): void => {
  const offending = options.find((option) => WAIT_FOR_TICKET.test(option))
  if (offending) {
    throw new OptionRefused(
      `Option "${offending}" offers waiting for another ticket: ` +
        'a blocked ticket already waits by itself before Build. ' +
        'Write options as answers for your next run.',
    )
  }
}

const FACTORY_ACTIONS = [
  /\bwaiv\w*/i,
  /\b(?:drop|skip)(?:s|ping|ped)?\b[^.]*?\b(?:criteri\w+|c\d+)\b/i,
  /\baccept(?:s|ing)?\s+(?:anyway|it|this|the\s+(?:ticket|patch|result|pr|criteri\w+))\b/i,
  /\bpass(?:es|ing)?\s+(?:this|it|the\s+(?:ticket|verification|check|review))\b/i,
  /\bmov\w*\b[^.]*\bfollow-?\s?up\b/i,
  /\bi\s+(?:ticked|dropped|waived)\b/i,
  /^\s*done\s*:/i,
]

const refuseFactoryActions = (options: string[]): void => {
  const offending = options.find((option) => FACTORY_ACTIONS.some((action) => action.test(option)))
  if (offending) {
    throw new OptionRefused(
      `Option "${offending}" promises a factory action, but a plain option is only a note to you. ` +
        'Pass the action as `suggestion` ({choice: "drop-criteria", criteria: [ids]}, "accept-anyway" or ' +
        '"back-to-brief") and write plain options as answers for your next run.',
    )
  }
}

export const ask = defineTool({
  name: 'ask',
  description:
    'Raises a question to the owner with 2 to 4 options and ends your run; options are answers for your next run, ' +
    'never stage moves or factory actions. ' +
    'To recommend a factory action pass `suggestion` ({choice: "drop-criteria" with criteria ids, "accept-anyway" ' +
    'or "back-to-brief"}): the card shows it as the recommended option, one click runs it, and one invalid in the ' +
    "ticket's stage is refused.",
  access: 'agent',
  input: z.strictObject({
    runId,
    leaseToken,
    question: z.string().trim().min(1).max(200),
    options: z.array(z.string().trim().min(1).max(100)).min(2).max(4),
    suggestion: suggestionSchema.optional(),
  }),
  run: async (input, context) => {
    await ownRun(context, input.runId)
    refuseStageMoves(input.options)
    refuseWaiting(input.options)
    refuseFactoryActions(input.options)
    const question = { text: input.question, options: input.options }
    const { suggestion } = input
    try {
      await askOwner(input.runId, input.leaseToken, { ...question, ...(suggestion && { suggestion }) }, context.deps)
    } catch (error) {
      if (error instanceof DecisionError) throw new OptionRefused(error.message)
      throw error
    }
    return { status: 'asked' as const }
  },
})
