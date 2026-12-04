import Link from 'next/link'
import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'
import type { HeldItem } from '../../../../core/intake/held'
import type { BoardCard } from '../../../../core/views/board'
import type { StageStat } from '../../../../core/views/stats'
import { isDimmed, STAGE_NAMES, whoOf, type Show } from '../../lib/factory'
import { LANE } from './lane-style'
import { HeldCard } from './HeldCard'
import { countLabel, countOf, mergedThisWeek } from './lane-count'
import { itemOf } from './lane-items'
import { SortableCards, type LaneMore } from './SortableCards'
import { TicketCard } from './TicketCard'

const DONE_SHOWN = 8
const FADE = 'transition-opacity duration-(--duration-state) ease-(--ease-out) motion-reduce:transition-none'

type Props = {
  stat: StageStat
  cards: BoardCard[]
  show: Show
  held?: HeldItem[]
  parked?: BoardCard[]
  more?: LaneMore
  count: number
}

const row = (key: string, dimmed: boolean, node: ReactNode) => (
  <li key={key} className={cn(FADE, dimmed && 'opacity-20')}>{node}</li>
)

const rowsOf = (list: BoardCard[], show: Show) =>
  list.map((card) => row(String(card.recordId), isDimmed(show, whoOf(card)), <TicketCard card={card} />))

function LaneCards({ props, cards }: { props: Props; cards: BoardCard[] }) {
  const { stat, show, held = [], parked = [], more } = props
  const done = stat.stage === 'done'
  return (
    <>
      {!done && <SortableCards items={cards.map((card) => itemOf(card, show))} more={more} />}
      <ul className="m-0 grid list-none grid-cols-[minmax(0,1fr)] gap-2 p-0">
        {done && rowsOf(cards.slice(0, DONE_SHOWN), show)}
        {rowsOf(parked, show)}
        {held.map((entry) => row(`held-${entry.itemId}`, isDimmed(show, 'others'), <HeldCard item={entry} />))}
      </ul>
      {done && cards.length > DONE_SHOWN && (
        <Link href="/inbox#done" className="small px-1 text-primary">{cards.length - DONE_SHOWN} more</Link>
      )}
    </>
  )
}

export function StageColumn(props: Props) {
  const { stat, cards: all, held = [], parked = [], count: total } = props
  const done = stat.stage === 'done'
  const cards = done ? mergedThisWeek(all) : all
  const count = countOf({ stat, cards: all, held, parked, total })
  return (
    <section className={cn(LANE, 'md:min-w-0 md:flex-1 md:basis-0')} aria-labelledby={`stage-${stat.stage}`}>
      <h2
        id={`stage-${stat.stage}`}
        className="small m-0 flex flex-wrap items-baseline justify-between gap-x-2 px-1 font-semibold"
      >
        <span>{STAGE_NAMES[stat.stage]}</span>
        <span className="mono font-normal text-muted-foreground">{countLabel(stat.stage, count)}</span>
      </h2>
      <LaneCards props={props} cards={cards} />
    </section>
  )
}
