import { useLinkStatus } from './Link'

export function LinkPending() {
  const { pending } = useLinkStatus()
  return <span hidden data-pending={pending} aria-busy={pending} />
}
