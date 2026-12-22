import type { BranchProtection } from '../mirror/facts'

export type FirstLook = {
  issues: {
    open: number
    readyForBrief: number
    needingInformation: number
    closedAsDuplicate: number
    withoutActivityForAYear: number
    heldForOutsideAuthor: number
    assignedToPerson: number
  }
  pullRequests: { open: number; closingAnIssue: number; notClosingAnIssue: number }
  repository: {
    requiredChecks: string[]
    syncCompleted: boolean
    issuesMirrored: number
    pullRequestsMirrored: number
    suggestForgeChecks: boolean
    repositories: RepositoryFacts[]
  }
}

export type RepositoryFacts = {
  repo: string
  defaultBranch: string | null
  branchProtected: BranchProtection | null
  requiredChecksOnForge: string[]
  hasAgentsFile: boolean | null
  issueForms: number | null
  readAt: string | null
}
