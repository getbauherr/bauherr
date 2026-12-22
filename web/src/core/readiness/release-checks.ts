import type { CheckId } from './checks'

export const RELEASE_CHECK_IDS = [
  'release-staging-deploy',
  'release-staging-address',
  'release-production-deploy',
  'release-version-input',
  'release-commit-endpoint',
  'release-last-version',
  'release-rights',
] as const satisfies readonly CheckId[]
