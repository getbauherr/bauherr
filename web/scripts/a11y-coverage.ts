import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import type { RouteObject } from 'react-router'
import { routes } from '../src/router'
import { exceptions } from './a11y-exceptions'

const pages = (list: RouteObject[], parent: string): string[] =>
  list.flatMap((r) => {
    if (r.path === '*') return []
    const path = [parent, r.path?.replace(/^\//, '').replace(/:(\w+)/g, '[$1]')].filter(Boolean).join('/')
    return r.children ? pages(r.children, path) : [`/${path}`]
  })

const e2e = join(import.meta.dirname, '..', 'e2e')
const spec = readFileSync(join(e2e, 'a11y.spec.ts'), 'utf8')
const imported = [...spec.matchAll(/from '\.\/([^']+)'/g)].map((m) => readFileSync(join(e2e, `${m[1]}.ts`), 'utf8'))
const routesIn = (text: string) => [...text.matchAll(/^\s+'(\/[^']*)':/gm)].map((m) => m[1]!)
const covered = new Set([spec, ...imported].flatMap(routesIn))

const all = pages(routes, '')
const missing = all.filter((r) => !covered.has(r) && !(r in exceptions))
const stale = [...covered, ...Object.keys(exceptions)].filter((r) => !all.includes(r))

if (missing.length || stale.length) {
  if (missing.length)
    console.error(
      'Pages without an axe scan (add to routes in e2e/a11y.spec.ts, ' +
        'or to scripts/a11y-exceptions.ts with a reason):\n' +
        missing.map((r) => `  ${r}`).join('\n'),
    )
  if (stale.length)
    console.error(`Listed in the spec or exceptions but no such route:\n${stale.map((r) => `  ${r}`).join('\n')}`)
  process.exit(1)
}
console.log(`a11y coverage: ${all.length} pages, ${Object.keys(exceptions).length} exception(s)`)
