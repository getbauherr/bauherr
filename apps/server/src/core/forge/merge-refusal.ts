import { HeadMoved } from './errors'

const FIXABLE = new RegExp(
  [
    'out of date',
    'not up to date',
    '\\bbehind\\b',
    'not mergeable',
    'conflict',
    'cannot be (cleanly )?(merged|created)',
    'head branch was modified',
    'head moved',
    'sha does not match',
  ].join('|'),
  'i',
)

export const isFixableRefusal = (error: unknown): boolean =>
  error instanceof HeadMoved || (error instanceof Error && FIXABLE.test(error.message))
