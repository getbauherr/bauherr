import type { StoredCard } from '../../../../core/record/store'
import type { TicketView } from '../../../../core/views/ticket'
import { questionFacts } from '../../lib/question-facts'
import { RefText } from '../RefText'
import { Positions } from './Positions'
import { Section } from './Section'

type Props = { view: TicketView; card: StoredCard }

function Asked({ view, card }: Props) {
  if (card.reason !== 'agent' || !card.text) return null
  return (
    <Section title="The agent asks">
      <p className="m-0">
        <RefText text={card.text} repo={view.record.source.repo} />
      </p>
    </Section>
  )
}

function Facts({ view, card }: Props) {
  const facts = questionFacts(view, card.reason)
  if (facts.length === 0) return null
  return (
    <Section title="Facts">
      <ul className="m-0 grid gap-1 pl-5">
        {facts.map((fact) => (
          <li key={fact}>{fact}</li>
        ))}
      </ul>
    </Section>
  )
}

function DeployChecks({ view, card }: Props) {
  if (view.deploy === null || card.reason !== 'deploy-stalled') return null
  return (
    <p className="m-0">
      <a href={view.deploy.url} target="_blank" rel="noreferrer" className="underline">
        See the checks of the merged change at the forge
      </a>
    </p>
  )
}

function PullLink({ view, card }: Props) {
  const merge = card.reason === 'failed-runs' && view.failures.at(-1)?.runId === 'merge'
  if (!merge || view.pullRequest === null) return null
  return (
    <p className="m-0">
      <a href={view.pullRequest.url} target="_blank" rel="noreferrer" className="underline">
        {`Open pull request #${view.pullRequest.number} at the forge`}
      </a>
    </p>
  )
}

export function QuestionFacts({ view, card }: Props) {
  return (
    <div className="grid gap-4 empty:hidden p-4">
      <Asked view={view} card={card} />
      <Facts view={view} card={card} />
      {view.positions && <Positions view={view} positions={view.positions} />}
      <DeployChecks view={view} card={card} />
      <PullLink view={view} card={card} />
    </div>
  )
}
