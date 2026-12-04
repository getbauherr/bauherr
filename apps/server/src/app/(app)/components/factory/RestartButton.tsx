'use client'
import { useState, useTransition } from 'react'
import { restartTicketRun } from '../../(shell)/tickets/run-actions'
import { Button } from '../ui/button'

export function RestartButton({ recordId }: { recordId: number }) {
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()
  const restart = () =>
    start(async () => {
      const result = await restartTicketRun(recordId)
      setError(result.error ?? null)
    })
  return (
    <div className="relative z-10 flex items-center gap-2">
      <Button type="button" variant="outline" size="xs" disabled={pending} onClick={restart}>
        Restart
      </Button>
      {error && (
        <span role="alert" className="small text-danger">
          {error}
        </span>
      )}
    </div>
  )
}
