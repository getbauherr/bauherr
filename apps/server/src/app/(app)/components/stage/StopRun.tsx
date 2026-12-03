'use client'
import { useState, useTransition } from 'react'
import { stopTicketRun } from '../../(shell)/tickets/run-actions'
import { Button } from '../ui/button'

export function StopRun({ recordId }: { recordId: number }) {
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()
  const stop = () =>
    start(async () => {
      const result = await stopTicketRun(recordId)
      setError(result.error ?? null)
    })
  return (
    <>
      <Button type="button" variant="outline" disabled={pending} onClick={stop}>
        Stop run
      </Button>
      {error && (
        <span role="alert" className="small text-danger">
          {error}
        </span>
      )}
    </>
  )
}
