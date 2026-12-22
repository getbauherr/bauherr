'use client'
import { useContext, useState } from 'react'
import { cn } from '@/lib/utils'
import type { AskModel } from '../../../lib/inbox-brief'
import { paper } from '../../assistant-ui/elements/surfaces'
import { indicatorSlot, OptionText, row } from '../../assistant-ui/elements/option-list-rows'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { RefChip } from '../../ticket/RefChip'
import { Receipt } from '../Receipt'
import { BriefChatContext } from './brief-chat'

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

const counterOf = ({ topics, index, total }: AskModel): string => {
  if (topics === null || topics.length === 0) return `Question ${index + 1} of ${total}`
  return `${topics.length} open ${topics.length === 1 ? 'topic' : 'topics'}: ${topics.join(', ')}`
}

function Header({ ask }: { ask: AskModel }) {
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2 px-2">
        <span className="mono text-muted-foreground">{counterOf(ask)}</span>
        <RefChip target={{ ref: ask.ref, label: ask.refLabel }} />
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
  if (chat?.approval) {
    const { staged, undo } = chat.approval
    return <Receipt staged={staged} recordId={staged.recordId} number={staged.number} onUndo={undo} />
  }
  const send = () => ready && !chat?.busy && chat?.answer(ask, own ? { own: text.trim() } : { option: picked })
  return (
    <div className={ROOT} data-open-decision>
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
      <div className="flex flex-wrap items-center gap-3">
        <Button disabled={!ready || chat?.busy} onClick={send}>
          Answer
        </Button>
        <Button variant="link" size="sm" className="text-muted-foreground" onClick={chat?.approveAsIs}>
          Approve as it is
        </Button>
      </div>
    </div>
  )
}
