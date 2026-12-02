'use client'
import { ArrowUpRightIcon, CheckIcon } from 'lucide-react'
import { useContext, useState } from 'react'
import { cn } from '@/lib/utils'
import type { AskModel } from '../../../lib/inbox-brief'
import { paper } from '../../assistant-ui/elements/surfaces'
import { indicatorSlot, OptionText, row } from '../../assistant-ui/elements/option-list-rows'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { BriefChatContext, replyText, type Reply } from './brief-chat'

export const ROOT = cn(paper, 'flex w-full min-w-0 flex-col gap-3 rounded-2xl p-3')
const DOT = 'h-5 w-3.5 min-w-0 p-0 hover:bg-transparent'
export const OWN_ID = 'own'
const ROW = 'h-auto justify-start whitespace-normal font-normal'

export const rowClass = (on: boolean) => cn(row, ROW, on ? 'bg-accent' : 'hover:bg-foreground/[0.035]')

export function Radio({ on }: { on: boolean }) {
  const ring = on ? 'border-primary' : 'border-foreground/25'
  return (
    <span aria-hidden className={indicatorSlot}>
      <span className={cn('flex size-3.5 items-center justify-center rounded-full border', ring)}>
        {on && <span className="bg-primary size-2 rounded-full" />}
      </span>
    </span>
  )
}

export function AskReceipt({ ask, reply }: { ask: AskModel; reply: Reply }) {
  const lead = 'own' in reply ? 'Your answer: ' : 'You chose: '
  return (
    <div className={cn(ROOT, 'gap-1')}>
      <span className="mono text-muted-foreground px-2">
        Question {ask.index + 1} of {ask.total} · {ask.question}
      </span>
      <p className={cn(row, 'text-foreground/80 m-0 items-center')}>
        <CheckIcon className="text-ok size-3.5 shrink-0" aria-hidden />
        <span className="small min-w-0 break-words">
          {lead}
          <strong>{replyText(ask, reply)}</strong>
        </span>
      </p>
    </div>
  )
}

function Header({ ask }: { ask: AskModel }) {
  const chat = useContext(BriefChatContext)
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2 px-2">
        <span className="mono text-muted-foreground">
          Question {ask.index + 1} of {ask.total}
        </span>
        <Button variant="ghost" size="sm" className="-mr-2" onClick={() => chat?.jump(ask.part)}>
          About: {ask.partLabel} <ArrowUpRightIcon />
        </Button>
      </div>
      <div className="bg-secondary mx-2 h-1 overflow-hidden rounded-full" role="presentation">
        <div className="bg-primary h-full" style={{ width: `${((ask.index + 1) / ask.total) * 100}%` }} />
      </div>
      <div className="grid gap-1 px-2">
        <h3 className="m-0 text-lg leading-tight font-bold">{ask.question}</h3>
        <p className="small text-muted-foreground m-0">{ask.why}</p>
      </div>
    </>
  )
}

type OwnProps = { on: boolean; text: string; onPick: () => void; onText: (value: string) => void; onEnter: () => void }

export function OwnRow({ on, text, onPick, onText, onEnter }: OwnProps) {
  return (
    <div className={cn(rowClass(on), 'cursor-default')}>
      <Button
        variant="ghost"
        role="radio"
        aria-checked={on}
        aria-label="Your own answer"
        onClick={onPick}
        className={DOT}
      >
        <Radio on={on} />
      </Button>
      <span className="flex min-w-0 flex-1 flex-col gap-1">
        <span className="text-[13.5px] leading-5">Your own answer</span>
        <Input
          aria-label="Your own answer text"
          value={text}
          placeholder="Write your own answer…"
          onFocus={onPick}
          onChange={(event) => onText(event.target.value)}
          onKeyDown={(event) => event.key === 'Enter' && onEnter()}
        />
      </span>
    </div>
  )
}

export function AskCard({ ask }: { ask: AskModel }) {
  const chat = useContext(BriefChatContext)
  const [picked, setPicked] = useState(ask.recommended)
  const [text, setText] = useState('')
  const own = picked === OWN_ID
  const ready = !own || text.trim() !== ''
  const send = () => ready && chat?.answer(ask.id, own ? { own: text.trim() } : { option: picked })
  return (
    <div className={ROOT}>
      <Header ask={ask} />
      <div role="radiogroup" aria-label={ask.question} className="grid gap-0.5">
        {ask.options.map((option) => (
          <Button
            key={option.id}
            variant="ghost"
            role="radio"
            aria-checked={picked === option.id}
            onClick={() => setPicked(option.id)}
            className={rowClass(picked === option.id)}
          >
            <Radio on={picked === option.id} />
            <OptionText
              option={{
                id: option.id,
                label: option.id === ask.recommended ? `${option.label} (Recommended)` : option.label,
                description: option.detail,
              }}
            />
          </Button>
        ))}
        <OwnRow
          on={own}
          text={text}
          onPick={() => setPicked(OWN_ID)}
          onText={(value) => {
            setText(value)
            setPicked(OWN_ID)
          }}
          onEnter={send}
        />
      </div>
      <Button className="self-start" disabled={!ready} onClick={send}>
        Answer
      </Button>
    </div>
  )
}
