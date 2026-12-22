export type OwnLoginForm = { githubLogin: string }

export type AgentKeyForm = { label: string }

export type GeneralForm = { name: string }

export type ModelsForm = {
  budgetUnit: string
  budgetAmount: string
  tier_cheap: string
  tier_standard: string
  tier_strong: string
}

export type DeleteWorkspaceForm = { confirm: string }

export type NewWorkspaceForm = { name: string; slug: string }

export type ConnectionForm = {
  id?: string
  kind: string
  name: string
  provider: string
  auth: string
  baseUrl: string
  appId: string
  installationId: string
  awsRegion: string
  vertexProject: string
  vertexRegion: string
  azureResource: string
  azureTenant: string
  azureClient: string
  writesMockups: string
  secret: string
}

export type NewBauherrForm = { email: string; role: string; workspaces: string[] }

export type NewProductOwnerForm = { email: string; workspace: string; scope: string; products: string[] }

export type BauherrForm = { role: string; workspaces: string[]; githubLogin: string; oidcSubject: string }

export type AssignmentForm = { workspace: string; scope: string; products: string[] }

export type RoleForm = { role: string; from: string }

export type NewProductForm = {
  name: string
  slug: string
  connection: string
  fullName: string
  repoOther: string
  open: string
}

export type RepositoryForm = { connection: string; fullName: string; readTickets: string }

export type PathSetsForm = { sets: string }

export type ProductStateForm = { state: string }

export type ExecutorForm = { executor: string }

export type ReleaseModeForm = { releaseMode: string }

export type IntakeForm = {
  outsideIssuesPerDay: string
  reporterRemindDays: string
  reporterSilentDays: string
  excludedLabels: string
  autoClose: string
}

export type GatesForm = {
  backlogBriefLimit: string
  autoAcceptMaxSendBack: string
  riskAreas: string[]
  autoAccept: string
}

export type ProofForm = { requiredChecks: string; deployChecks: string; deployWaitMinutes: string; stagingUrl: string }

export type ReadinessCheckForm = { check: string }

export type AlertsForm = { incidentIntake: string }

export type RemoveForm = { collection: string; id: string }
