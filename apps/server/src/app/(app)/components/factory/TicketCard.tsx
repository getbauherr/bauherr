import Link from 'next/link'
import { cn } from '@/lib/utils'
import type { BoardCard } from '../../../../core/views/board'
import { CardBadge } from './CardBadge'
import { Time } from '../Time'
import { TicketRef } from '../TicketRef'
import { captionOf, sinceOf } from './card-caption'
import { CardGrip } from './card-controls'
import { CardMenu } from './CardMenu'
import { CardProgress } from './CardProgress'
import { RelationTag } from './RelationScope'
import { RestartButton } from './RestartButton'

const CARD = cn(
  'relative grid min-w-0 grid-cols-[minmax(0,1fr)] gap-1.5 rounded-lg border border-border',
  'bg-card px-3 py-2.5 shadow-xs',
)
const FOCUS = 'has-[[data-card-link]:focus-visible]:ring-2 has-[[data-card-link]:focus-visible]:ring-primary'
const SELECTION = cn(
  'has-[[data-rel=dim]]:opacity-20 has-[[data-rel=related]]:outline-2 has-[[data-rel=related]]:outline-dashed',
  'has-[[data-rel=related]]:outline-primary has-[[data-rel=selected]]:outline-2',
  'has-[[data-rel=selected]]:outline-solid has-[[data-rel=selected]]:outline-primary',
)
const LINK = "line-clamp-2 min-h-6 font-medium leading-5 after:absolute after:inset-0 after:content-['']"

export async function TicketCard({ card }: { card: BoardCard }) {
  const caption = captionOf(card)
  const { relations } = card
  const stale = card.silentMinutes !== null
  return (
    <div
      className={cn(CARD, FOCUS, SELECTION, stale && 'border-dashed')}
      data-blocked={(relations?.blockedBy.length ?? 0) > 0 || undefined}
    >
      <div className="flex w-full items-start gap-2">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1">
          <CardGrip />
          <TicketRef
            recordId={card.recordId}
            number={card.number}
            className="inline-flex h-6 items-center text-muted-foreground no-underline"
          />
          <CardBadge card={card} />
          <RelationTag recordId={card.recordId} number={card.number} relations={relations} />
        </div>
        <CardMenu />
      </div>
      <Link href={`/tickets/${card.recordId}`} data-card-link className={LINK}>
        {card.title}
      </Link>
      {card.progress && <CardProgress progress={card.progress} />}
      <p className="small m-0 truncate text-muted-foreground" title={caption ?? undefined}>
        {caption && <>{caption} · </>}
        <Time iso={sinceOf(card)} />
      </p>
      {stale && <RestartButton recordId={card.recordId} />}
    </div>
  )
}
