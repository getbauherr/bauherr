import type { AppEvent, AutoAccepted, EventOf, EventType } from '../events'

type Labels = { [T in EventType]: (event: EventOf<T>) => string }

const WRITES: Record<EventOf<'forge.write.done'>['data']['kind'], string> = {
  'stage-label': 'the stage label',
  'status-comment': 'the status comment',
  question: 'a question comment',
  merge: 'the merge',
  close: 'closing the issue',
  reopen: 'reopening the issue',
  'pull-request': 'opening the pull request',
  review: 'a review comment',
  'relation-add': 'a ticket relation',
  'relation-remove': 'removing a ticket relation',
  comment: 'a request comment',
  'update-branch': 'bringing the branch up to date',
}

export const autoAcceptedText = (auto: AutoAccepted): string =>
  `Accepted by the factory: ${auto.door}, ${auto.criteriaMet}/${auto.criteriaTotal} met, ` +
  `send-back ${Math.round(auto.sendBackPercent)} %`

const EXCERPT = 80

const commentLabel = (data: EventOf<'request.commented'>['data']): string => {
  const text = data.text.replace(/\s+/g, ' ').trim()
  const excerpt = text.length > EXCERPT ? `${text.slice(0, EXCERPT)}…` : text
  const files = data.files === 0 ? '' : ` (${data.files} ${data.files === 1 ? 'file' : 'files'})`
  return `Comment by ${data.author}${excerpt ? `: ${excerpt}` : ''}${files}`
}

const article = (word: string): string => (/^[aeiou]/.test(word) ? 'An' : 'A')

const runOf = (stage: string): string => {
  return `${article(stage)} ${stage} run`
}

const CLOSED_LABELS = {
  discarded: 'The owner discarded the ticket',
  'closed-on-forge': 'The issue was closed on the forge',
  archived: 'The ticket was archived',
}

const LABELS: Labels = {
  'intake.accepted': () => 'The issue was accepted and goes to a Brief',
  'intake.asked': (e) => `The reporter was asked questions (round ${e.data.round})`,
  'reporter.replied': () => 'The reporter replied',
  'reporter.reminded': () => 'The reporter was reminded of the open questions',
  'reporter.silent': () => 'The reporter did not answer in time',
  'intake.closed': (e) => `The issue was closed as ${e.data.reason.replace(/-/g, ' ')}`,
  'intake.disputed': () => 'The agent disputes that this is a change to make',
  'run.started': (e) => `${runOf(e.data.stage)} was queued`,
  'run.failed': (e) => `${runOf(e.data.stage)} failed: ${e.data.reason}`,
  'run.expired': (e) => `${runOf(e.data.stage)} expired: ${e.data.reason}`,
  'run.released': (e) => `${runOf(e.data.stage)} was released`,
  'brief.submitted': () => 'A Brief was submitted',
  'brief.approved': (e) => (e.data.by === 'owner' ? 'The owner approved the Brief' : 'The Brief was approved by rule'),
  'brief.changes-requested': (e) => `The owner asked for changes to the Brief: ${e.data.note}`,
  'brief.discarded': () => 'The Brief was discarded and the ticket closed',
  'brief.refined': (e) =>
    e.data.changes.length === 0
      ? `The factory refined the Brief with the owner: ${e.data.reply}`
      : `The factory refined the Brief (${e.data.changes.join(', ')}): ${e.data.reply}`,
  'brief.refine-failed': (e) => `The factory could not refine the Brief after the owner's answer: ${e.data.reason}`,
  'build.submitted': (e) => `A patch was submitted as pull request #${e.data.pr}`,
  'build.already-done': (e) => `The builder found the work already done by ${e.data.by}`,
  'ticket.done-elsewhere': () => 'The owner closed the ticket as done by other work',
  'pull.adopted': (e) => `Pull request #${e.data.pr} was adopted at ${e.data.headSha.slice(0, 7)}`,
  'pull.conflicted': (e) => `The pull request conflicts with ${e.data.base} and needs a rebase`,
  'pull.updated': (e) => `The branch was brought up to date at ${e.data.headSha.slice(0, 7)}`,
  'checks.finished': (e) => (e.data.passed ? 'The checks passed' : 'The checks failed'),
  'review.submitted': (e) =>
    e.data.findings === 0
      ? 'The reviewer found nothing'
      : `The reviewer found ${e.data.findings} ${e.data.findings === 1 ? 'finding' : 'findings'}`,
  'verify.passed': () => 'Verification passed',
  'verify.changes': () => 'Verification asked for changes',
  'ship.merged': (e) => `The pull request was merged (${e.data.sha.slice(0, 7)})`,
  'ship.deployed': () => 'The change was deployed',
  'ship.deploy-stalled': (e) =>
    e.data.reason === 'failed'
      ? `A deploy check failed: ${e.data.checks.join(', ')}`
      : `No deploy result arrived in time for: ${e.data.checks.join(', ')}`,
  'result.accepted': (e) => (e.data.auto ? autoAcceptedText(e.data.auto) : 'The owner accepted the Result'),
  'result.sent-back': (e) => `The owner sent the Result back: ${e.data.note}`,
  'production.approved': () => 'The owner approved production',
  'production.held': () => 'The owner holds production',
  'owner.note': (e) => `The owner left a note: ${e.data.note}`,
  'request.commented': (e) => commentLabel(e.data),
  'run.comments.delivered': (e) =>
    `${e.data.count === 1 ? 'A new comment was' : `${e.data.count} new comments were`} handed to the agent`,
  'ticket.closed': (e) =>
    e.data.note === undefined ? CLOSED_LABELS[e.data.reason] : `${CLOSED_LABELS[e.data.reason]}: ${e.data.note}`,
  'ticket.restored': () => 'The ticket was restored and its stage runs again',
  'ticket.blocked': (e) => (e.data.reason === null ? 'The ticket is unblocked' : `Build waits: ${e.data.reason}`),
  'criteria.dropped': (e) =>
    `The owner dropped ${e.data.criteria.join(', ')}${e.data.note === '' ? '' : `: ${e.data.note}`}`,
  'verify.overridden': () => 'The owner accepted the patch without a passing verification',
  'question.asked': (e) => `The factory asked the owner a question (${e.data.reason.replace(/-/g, ' ')})`,
  'question.answered': (e) => `The owner answered: ${e.data.option.replace(/-/g, ' ')}`,
  'forge.write.started': (e) => `Writing ${WRITES[e.data.kind]} to the forge`,
  'forge.write.done': (e) => `Wrote ${WRITES[e.data.kind]} to the forge`,
  'forge.write.failed': (e) => `Writing ${WRITES[e.data.kind]} to the forge failed: ${e.data.reason}`,
  'forge.write.deferred': (e) => `Drafted ${WRITES[e.data.kind]}: it is sent when the Product is switched on`,
}

const label = <T extends EventType>(event: EventOf<T>): string => LABELS[event.type](event)

export const labelOf = (event: AppEvent): string => label(event)
