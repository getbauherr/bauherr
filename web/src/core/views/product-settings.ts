export type SourceState = {
  id: number
  repo: string
  connection: string | null
  importedAt: string | null
  lastPolledAt: string | null
  lastError: string | null
  issuesMirrored: number
  pullRequestsMirrored: number
}

export type ProductSettings = {
  id: number
  name: string
  slug: string
  state: 'observing' | 'active'
  executor: 'session' | 'runner'
  releaseMode: 'factory' | 'direct'
  riskAreas: string[]
  pathSets: Record<string, string[]>
  requiredChecks: string
  deployChecks: string
  deployWaitMinutes: number
  stagingUrl: string
  autoClose: boolean
  excludedLabels: string[]
  outsideIssuesPerDay: number
  reporterRemindDays: number
  reporterSilentDays: number
  backlogBriefLimit: number
  autoAccept: boolean
  autoAcceptMaxSendBack: number
  repositories: { id: number; fullName: string }[]
  sources: SourceState[]
}
