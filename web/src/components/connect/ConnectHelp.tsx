import Link from '@/components/Link'
import { connectPrompt } from '../../lib/connect-prompt'
import { CopyButton } from '../CopyButton'

export function ConnectHelp({ role }: { role: string }) {
  return (
    <span className="inline-flex flex-wrap items-center gap-x-3 gap-y-1 align-middle">
      <CopyButton text={connectPrompt(role)} label={`Copy prompt for ${role}`} size="sm" />
      <Link href="/settings/api-key" className="small text-muted-foreground underline underline-offset-2">
        First time? Set up the connection
      </Link>
    </span>
  )
}
