'use client'
import { useRevalidator } from 'react-router'
import { toast } from 'sonner'
import { noteUndone } from '@/api/actions/inbox'
import { decideTicket } from '@/api/actions/tickets'
import { sendComment } from '../../lib/inbox-send'
import { UNDO_MS } from '../../lib/inbox-words'
import { usePendingDecisions, type Staged } from './use-pending-decisions'

const run = async ({ input, comment, recordId }: Staged): Promise<string | null> =>
  comment === undefined ? ((await decideTicket(input)).error ?? null) : sendComment(recordId, comment)

const notify = ({ key, receipt, number }: Staged, undo: () => void) =>
  toast(`${receipt} on #${number}`, { id: key, duration: UNDO_MS, action: { label: 'Undo', onClick: undo } })

export function useTicketDecisions() {
  const { revalidate } = useRevalidator()
  return usePendingDecisions({
    run,
    notify,
    delay: UNDO_MS,
    onCommit: ({ key }) => void toast.dismiss(key),
    onError: (_staged, message) => toast.error(message),
    onUndo: (staged) => {
      if (staged.steered) void noteUndone(staged.recordId).then(() => revalidate())
    },
    onSettled: () => revalidate(),
  })
}
