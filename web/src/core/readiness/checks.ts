import type { RiskSuggestion } from './suggest'

export const CHECK_IDS = [
  'required-checks',
  'ci-runs',
  'risk-areas',
  'agents-file',
  'issue-forms',
  'sessions',
  'branch-protection',
  'checks-not-started',
  'release-staging-deploy',
  'release-staging-address',
  'release-production-deploy',
  'release-version-input',
  'release-commit-endpoint',
  'release-last-version',
  'release-rights',
] as const

export type CheckId = (typeof CHECK_IDS)[number]

export type Change =
  | { setting: 'required-checks'; names: string[] }
  | { setting: 'risk-areas'; sets: RiskSuggestion[] }

export type Fix =
  | { kind: 'setting'; label: string; change: Change }
  | { kind: 'ticket'; label: string; title: string; ask: string }
  | { kind: 'link'; label: string; href: string }

export type Status = 'ready' | 'gap' | 'unknown' | 'note'

export type Finding = { id: CheckId; status: Status; title: string; detail: string; fix: Fix | null }

const listOf = (names: string[]): string => names.join(', ')

export const describeChange = (change: Change): string =>
  change.setting === 'required-checks'
    ? listOf(change.names)
    : change.sets.map((set) => `${set.name}: ${listOf(set.paths)}`).join('\n')
