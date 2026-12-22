import { redirect, type LoaderFunctionArgs } from 'react-router'
import { api } from '@/api/client'
import { idOf, orNull } from '@/api/session'
import type { RunTarget } from '@/api/types/pages'
import { EmptyState } from '@/components/EmptyState'
import { stageHref } from '@/lib/stage'

const GONE = { href: '/', label: 'Back to the Factory' }

export async function loader({ params }: LoaderFunctionArgs) {
  const runId = idOf(params.id)
  const run = runId ? await api.get<RunTarget>(`/api/runs/${runId}`).catch(orNull) : null
  return run ? redirect(stageHref(run.recordId, run.stage)) : null
}

export function Component() {
  return <EmptyState text="This run does not exist." action={GONE} />
}
