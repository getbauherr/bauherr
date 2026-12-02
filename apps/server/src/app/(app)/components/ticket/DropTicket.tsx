'use client'
import { Trash2Icon } from 'lucide-react'
import { useState, useTransition } from 'react'
import { archiveTicket, discardTicket } from '../../(shell)/tickets/archive-actions'
import { OptionText } from '../assistant-ui/elements/option-list-rows'
import { Radio, rowClass } from '../inbox/brief/AskCard'
import { Button } from '../ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '../ui/dialog'
import { Textarea } from '../ui/textarea'

type Mode = 'archive' | 'discard'

const CHOICES: { id: Mode; label: string; description: string; action: string }[] = [
  {
    id: 'archive',
    label: 'Archive (Recommended)',
    description: 'Not now. The ticket leaves the Inbox and the Factory; restore it later from this page.',
    action: 'Archive ticket',
  },
  {
    id: 'discard',
    label: 'Discard',
    description: 'Never. The issue is closed as not planned on the forge.',
    action: 'Discard ticket',
  },
]

function Choices({ mode, onPick }: { mode: Mode; onPick: (mode: Mode) => void }) {
  return (
    <div role="radiogroup" aria-label="How to drop" className="grid gap-0.5">
      {CHOICES.map((entry) => (
        <Button
          key={entry.id}
          variant="ghost"
          role="radio"
          aria-checked={mode === entry.id}
          onClick={() => onPick(entry.id)}
          className={rowClass(mode === entry.id)}
        >
          <Radio on={mode === entry.id} />
          <OptionText option={entry} />
        </Button>
      ))}
    </div>
  )
}

type Parts = { number: number; title: string }[]

function OpenParts({ parts }: { parts: Parts }) {
  if (parts.length === 0) return null
  return (
    <div className="small grid gap-1">
      <p className="m-0 font-medium">Parts still open</p>
      <ul className="m-0 grid list-none gap-0.5 p-0">
        {parts.map((part) => (
          <li key={part.number}>
            <span className="mono">#{part.number}</span> {part.title}
          </li>
        ))}
      </ul>
    </div>
  )
}

type Props = { recordId: number; number: number; openParts: Parts }

function useDrop(recordId: number, onDone: () => void) {
  const [mode, setMode] = useState<Mode>('archive')
  const [reason, setReason] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()
  const press = () =>
    start(async () => {
      const text = reason.trim()
      const input = { recordId, ...(text === '' ? {} : { reason: text }) }
      const result = await (mode === 'archive' ? archiveTicket(input) : discardTicket(input))
      setError(result.error ?? null)
      if (!result.error) onDone()
    })
  return { mode, setMode, reason, setReason, error, pending, press }
}

export function DropTicket({ recordId, number, openParts }: Props) {
  const [open, setOpen] = useState(false)
  const drop = useDrop(recordId, () => setOpen(false))
  const action = CHOICES.find((entry) => entry.id === drop.mode)?.action
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button type="button" variant="outline" size="sm" className="text-destructive">
          <Trash2Icon aria-hidden /> Drop ticket
        </Button>
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Drop #{number}?</DialogTitle>
          <DialogDescription>You do not have to answer the questions of the ticket first.</DialogDescription>
        </DialogHeader>
        <Choices mode={drop.mode} onPick={drop.setMode} />
        <Textarea
          aria-label="Reason"
          placeholder="Reason (optional)"
          rows={2}
          value={drop.reason}
          onChange={(event) => drop.setReason(event.target.value)}
        />
        <OpenParts parts={openParts} />
        {drop.error && <p role="alert" className="small text-destructive">{drop.error}</p>}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={() => setOpen(false)}>
            Keep ticket
          </Button>
          <Button
            type="button"
            variant="outline"
            className="text-destructive"
            disabled={drop.pending}
            onClick={drop.press}
          >
            {action}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
