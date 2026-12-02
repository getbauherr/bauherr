'use client'
import { useState, useTransition } from 'react'
import { restoreTicket } from '../../(shell)/tickets/archive-actions'
import type { TicketView } from '../../../../core/views/ticket'
import { Button } from '../ui/button'
import { Card } from './Section'

function Restore({ recordId }: { recordId: number }) {
  const [error, setError] = useState<string | null>(null)
  const [pending, start] = useTransition()
  const press = () =>
    start(async () => {
      const result = await restoreTicket({ recordId })
      setError(result.error ?? null)
    })
  return (
    <>
      <Button type="button" disabled={pending} onClick={press}>
        Restore
      </Button>
      {error && <span role="alert" className="small text-destructive">{error}</span>}
    </>
  )
}

type ControlProps = { view: TicketView; may: boolean }

export function RestoreControl({ view, may }: ControlProps) {
  if (!view.restorable) return null
  return (
    <Card>
      <p>
        {view.archived
          ? 'Archived. The ticket is out of the lists and its issue is closed on the forge.'
          : 'Closed on the forge. The ticket is out of the lists; restoring reopens its issue.'}
      </p>
      {may && (
        <div className="flex flex-wrap items-center gap-3">
          <Restore recordId={view.recordId} />
        </div>
      )}
    </Card>
  )
}
