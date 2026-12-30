export const DAYS = { min: 1, max: 90 } as const

export const LIMIT = { min: 1, max: 50 } as const

export const DEPLOY_MINUTES = { min: 5, max: 1440 } as const

export const namesIn = (text: string): string[] => [
  ...new Set(
    text
      .split(',')
      .map((name) => name.trim())
      .filter((name) => name !== ''),
  ),
]

export const PERCENT = { min: 0, max: 100 } as const
