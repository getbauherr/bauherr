'use client'
import { useRouter } from 'next/navigation'
import { toast } from 'sonner'
import { noteUndone } from '../../(shell)/inbox/steer'
import { decideTicket } from '../../(shell)/tickets/actions'
import { sendComment } from '../../lib/inbox-send'
import { UNDO_MS } from '../../lib/inbox-words'
import { usePendingDecisions, type Staged } from './use-pending-decisions'

const run = async ({ input, comment, recordId }: Staged): Promise<string | null> =>
  comment === undefined ? ((await decideTicket(input)).error ?? null) : sendComment(recordId, comment)

const notify = ({ key, receipt, number }: Staged, undo: () => void) =>
  toast(`${receipt} on #${number}`, { id: key, duration: UNDO_MS, action: { label: 'Undo', onClick: undo } })

export function useTicketDecisions() {
  const router = useRouter()
  return usePendingDecisions({
    run,
    notify,
    delay: UNDO_MS,
    onCommit: ({ key }) => void toast.dismiss(key),
    onError: (_staged, message) => toast.error(message),
    onUndo: (staged) => {
      if (staged.steered) void noteUndone(staged.recordId).then(() => router.refresh())
    },
    onSettled: () => router.refresh(),
  })
}
