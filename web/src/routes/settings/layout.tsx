import { BauherrOnly } from '@/components/BauherrOnly'
import { SettingsNav } from '@/components/SettingsNav'
import { useMe } from '@/lib/shell-context'
import { PendingOutlet, SETTINGS_SKELETONS } from '../shell'

function Layout() {
  const me = useMe()
  return (
    <div
      className={
        'grid grid-cols-[200px_minmax(0,1fr)] items-start gap-8 ' +
        'max-sm:grid-cols-[minmax(0,1fr)] max-sm:gap-4 max-sm:pb-18'
      }
    >
      <SettingsNav admin={me.admin} />
      <div className="flex w-full max-w-210 min-w-0 flex-col gap-4">
        <h1 className="sr-only">Settings</h1>
        <PendingOutlet skeletons={SETTINGS_SKELETONS} />
      </div>
    </div>
  )
}

export function Component() {
  return (
    <BauherrOnly>
      <Layout />
    </BauherrOnly>
  )
}
