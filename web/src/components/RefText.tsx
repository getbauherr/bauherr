import { useTicketRefs } from '@/lib/shell-context'
import { RefTextView } from './RefTextView'

export function RefText({ text, repo }: { text: string; repo: string }) {
  return <RefTextView text={text} repo={repo} refs={useTicketRefs()} />
}
