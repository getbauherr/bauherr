'use client'
import { SendIcon } from 'lucide-react'
import { useState, useTransition, type FormEvent } from 'react'
import { steerRun } from '../../(shell)/tickets/run-actions'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Label } from '../ui/label'

export function SteerBox({ recordId }: { recordId: number }) {
  const [text, setText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()
  const send = (event: FormEvent) => {
    event.preventDefault()
    if (text.trim() === '') return
    start(async () => {
      const result = await steerRun({ recordId, text })
      setError(result.error ?? null)
      if (!result.error) setText('')
    })
  }
  return (
    <form onSubmit={send} className="mt-3 flex flex-wrap gap-2" aria-label="Steer this run">
      <Label htmlFor="steer" className="small w-full text-muted-foreground">
        Steer this run. The message goes to the running agent.
      </Label>
      <Input
        id="steer"
        value={text}
        onChange={(event) => setText(event.target.value)}
        placeholder="e.g. keep node --test for packages/runner until the last step"
        className="min-h-10 flex-1 basis-64"
      />
      <Button type="submit" disabled={pending || text.trim() === ''}>
        <SendIcon aria-hidden />
        Send
      </Button>
      {error && (
        <p role="alert" className="small m-0 w-full text-danger">
          {error}
        </p>
      )}
    </form>
  )
}
