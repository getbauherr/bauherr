'use client'
import { CheckIcon, ChevronLeftIcon } from 'lucide-react'
import Link from 'next/link'
import type { ReactNode } from 'react'
import type { AskModel, BriefModel } from '../../../lib/inbox-brief'
import type { ThreadModel } from '../../../lib/inbox-thread'
import { Badge } from '../../ui/badge'
import { Button } from '../../ui/button'
import { Sheet, SheetContent, SheetTitle, SheetTrigger } from '../../ui/sheet'
import { BriefDocument } from './BriefDocument'
import { replyText, type BriefChat } from './brief-chat'

const FRAME = ['grid items-start gap-4 pb-20', 'min-[1100px]:grid-cols-[minmax(0,1fr)_26rem]'].join(' ')

const CHAT = [
  'min-w-0 flex flex-col gap-2 min-[1100px]:sticky min-[1100px]:top-4 min-[1100px]:min-h-[calc(100dvh-2rem)]',
  '[&_.aui-thread-root]:h-auto [&_.aui-thread-root]:flex-1',
  '[&_[data-slot$=thread-viewport]]:overflow-visible',
  '[&_.aui-thread-viewport-footer]:bottom-4',
].join(' ')

const PILL = [
  'bg-primary text-primary-foreground fixed inset-x-4 bottom-4 z-30 rounded-full px-4 py-3 text-center',
  'min-[1100px]:hidden',
].join(' ')

function Decisions({ brief, chat }: { brief: BriefModel; chat: BriefChat }) {
  const done = brief.asks.filter((ask) => chat.replies[ask.id] !== undefined)
  if (done.length === 0) return null
  return (
    <div className="small flex w-full flex-wrap items-center gap-x-4 gap-y-1">
      <p className="mono text-muted-foreground m-0">
        Your decisions ({done.length}/{brief.asks.length})
      </p>
      {done.map((ask) => (
        <p key={ask.id} className="m-0 flex items-center gap-2">
          <CheckIcon className="text-ok size-3.5 shrink-0" aria-hidden />
          <span className="truncate">{replyText(ask, chat.replies[ask.id])}</span>
        </p>
      ))}
    </div>
  )
}

type BackProps = { sheet: boolean; onSheet: (open: boolean) => void; list: ReactNode }

function Back({ sheet, onSheet, list }: BackProps) {
  return (
    <Sheet open={sheet} onOpenChange={onSheet}>
      <SheetTrigger asChild>
        <Button variant="ghost" size="sm" className="mb-1">
          <ChevronLeftIcon /> Back to Inbox
        </Button>
      </SheetTrigger>
      <SheetContent side="left" className="w-80 overflow-y-auto p-3">
        <SheetTitle className="sr-only">Inbox</SheetTitle>
        {list}
      </SheetContent>
    </Sheet>
  )
}

type Props = BackProps & { thread: ThreadModel; brief: BriefModel; chat: BriefChat; children: ReactNode }

export function BriefFrame({ thread, brief, chat, children, ...back }: Props) {
  const open: AskModel | undefined = brief.asks.find((ask) => chat.replies[ask.id] === undefined)
  return (
    <>
      <div className={FRAME}>
        <main className="min-w-0">
          <Back {...back} />
          <header className="mb-2 flex flex-wrap items-center gap-3 px-4">
            <Link href={thread.href ?? '/inbox'} className="mono text-muted-foreground hover:underline">
              #{thread.number}
            </Link>
            <h2 className="m-0 text-xl font-bold">{thread.title}</h2>
            <Badge variant="outline">Brief, waiting on you</Badge>
            <Decisions brief={brief} chat={chat} />
          </header>
          <BriefDocument brief={brief} flash={chat.flash} asked={open?.part ?? null} />
        </main>
        <aside id="chat" aria-label="Factory chat" className={CHAT}>
          {children}
        </aside>
      </div>
      {open && (
        <a href="#chat" className={PILL}>
          Question {open.index + 1} of {open.total}: answer in the chat
        </a>
      )}
    </>
  )
}
