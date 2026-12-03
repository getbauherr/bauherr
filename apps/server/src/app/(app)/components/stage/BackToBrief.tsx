'use client'
import { useState, useTransition } from 'react'
import { decideTicket } from '../../(shell)/tickets/actions'
import { NOTE_PROMPTS, NOTE_SAYS } from '../../lib/ticket-words'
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

export function BackToBrief({ recordId }: { recordId: number }) {
  const [open, setOpen] = useState(false)
  const [note, setNote] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()
  const press = () =>
    start(async () => {
      const result = await decideTicket({ recordId, ask: 'working', choice: 'back-to-brief', seq: 0, note })
      setError(result.error ?? null)
      if (!result.error) setOpen(false)
    })
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button type="button" variant="ghost" size="sm">
          Back to Brief
        </Button>
      </DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Send the ticket back to Brief?</DialogTitle>
          <DialogDescription>{NOTE_PROMPTS['working/back-to-brief']}</DialogDescription>
        </DialogHeader>
        <Textarea
          aria-label={NOTE_SAYS['working/back-to-brief']}
          placeholder={NOTE_SAYS['working/back-to-brief']}
          rows={3}
          value={note}
          onChange={(event) => setNote(event.target.value)}
        />
        {error && (
          <p role="alert" className="small text-destructive">
            {error}
          </p>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={() => setOpen(false)}>
            Keep it in its stage
          </Button>
          <Button type="button" disabled={pending || note.trim() === ''} onClick={press}>
            Back to Brief
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
