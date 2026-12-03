import type { NoAgentHold } from '../../../../core/views/holds'
import { STAGE_NAMES } from '../../lib/factory'
import { ConnectHelp } from './ConnectHelp'
import { MeasuredBar } from './MeasuredBar'

const plural = (n: number): string => (n === 1 ? 'run waits' : 'runs wait')

export function ConnectBar({ holds }: { holds: NoAgentHold[] }) {
  if (holds.length === 0) return null
  return (
    <MeasuredBar label="No session connected">
      {holds.map((hold) => (
        <p key={hold.role} className="small m-0 flex flex-wrap items-center gap-x-3 gap-y-1">
          <span>
            No {hold.role} is connected: {hold.queued} {plural(hold.queued)} (
            {hold.byStage.map((row) => `${STAGE_NAMES[row.stage]} ${row.queued}`).join(', ')}).
          </span>
          <ConnectHelp role={hold.role} />
        </p>
      ))}
    </MeasuredBar>
  )
}
