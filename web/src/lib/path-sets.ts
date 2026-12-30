export type PathSets = Record<string, string[]>

export const formatPathSets = (sets: PathSets | null | undefined): string =>
  Object.entries(sets ?? {})
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name, globs]) => `${name}:${globs.length ? ' ' + globs.join(', ') : ''}`)
    .join('\n')
