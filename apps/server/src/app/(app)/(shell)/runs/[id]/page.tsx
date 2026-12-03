import { redirect } from 'next/navigation'
import { RunNotFound } from '../../../../../core/run/errors'
import { runPage } from '../../../../../core/views/run'
import { EmptyState } from '../../../components/EmptyState'
import { currentWorkspace, payloadClient } from '../../../lib/session'
import { stageHref } from '../../../lib/stage'

export const dynamic = 'force-dynamic'

const GONE = { href: '/', label: 'Back to the Factory' }

export default async function RunPageRoute({ params }: { params: Promise<{ id: string }> }) {
  const { workspace } = await currentWorkspace()
  const runId = Number((await params).id)
  if (!workspace || !Number.isInteger(runId) || runId <= 0) {
    return <EmptyState text="This run does not exist." action={GONE} />
  }
  const run = await runPage(await payloadClient(), { workspace: workspace.id, runId, withCost: false }).catch(
    (error: unknown) => {
      if (error instanceof RunNotFound) return null
      throw error
    },
  )
  if (!run) return <EmptyState text="This run does not exist." action={GONE} />
  redirect(stageHref(run.ticket.recordId, run.stage))
}
