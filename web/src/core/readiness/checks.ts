export type { CheckId } from '@/api/generated/CheckId'
import type { FixChange as Change } from '@/api/generated/FixChange'
export type { Fix } from '@/api/generated/Fix'
export type { CheckState as Status } from '@/api/generated/CheckState'
export type { ReadinessFinding as Finding } from '@/api/generated/ReadinessFinding'

export type { Change }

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

const listOf = (names: string[]): string => names.join(', ')

export const describeChange = (change: Change): string =>
  change.setting === 'required-checks'
    ? listOf(change.names)
    : change.sets.map((set) => `${set.name}: ${listOf(set.paths)}`).join('\n')
