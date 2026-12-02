import type { Decision } from '../../../../core/record/schema'
import { Section } from './Section'
import { RefText } from '../RefText'

const BY = { owner: 'by you', factory: 'by the factory' } as const

export function AnsweredDecisions({ decisions, repo }: { decisions: Decision[]; repo: string }) {
  if (decisions.length === 0) return null
  return (
    <Section title="Decisions">
      <ul className="m-0 grid gap-2 pl-5">
        {decisions.map((decision) => {
          const chosen = decision.options.find((option) => option.id === decision.answer)
          const own = decision.text
          return (
            <li key={decision.id}>
              <RefText text={decision.question} repo={repo} />{' '}
              <span className="font-medium">
                {own ?? (chosen ? <RefText text={chosen.label} repo={repo} /> : 'Open')}
              </span>
              {decision.by && <span className="small text-muted-foreground"> {BY[decision.by]}</span>}
            </li>
          )
        })}
      </ul>
    </Section>
  )
}
