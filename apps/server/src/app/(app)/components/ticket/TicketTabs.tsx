import Link from 'next/link'
import { cn } from '@/lib/utils'
import { TABS, TAB_LABELS, ticketHref, type ChatTab, type Tab } from '../../lib/ticket'
import { Badge } from '../ui/badge'

type Props = { recordId: number; current: Tab; waits: ChatTab | null }

export function TicketTabs({ recordId, current, waits }: Props) {
  return (
    <nav aria-label="Ticket tabs" className="flex gap-1 border-b border-border">
      {TABS.map((tab) => (
        <Link
          key={tab}
          href={ticketHref(recordId, tab)}
          aria-current={tab === current ? 'page' : undefined}
          className={cn(
            'flex items-center gap-2 rounded-t-md px-3 py-2 text-muted-foreground outline-none hover:text-foreground',
            'focus-visible:ring-2 focus-visible:ring-ring',
            tab === current && 'bg-accent font-medium text-foreground',
          )}
        >
          {TAB_LABELS[tab]}
          {waits === tab && <Badge variant="warn">Waits on you</Badge>}
        </Link>
      ))}
    </nav>
  )
}
