import { afterAll, beforeAll, describe, expect, it, mock } from 'bun:test'
import { BAUHERR_PAGES, OPEN_PAGES, PO_PAGES } from './helpers/guard-lists'
import {
  APP,
  type Guard,
  notFound,
  pageModules,
  partition,
  session,
  setupGuard,
  teardownGuard,
  nextHeadersMock,
  rejectionOf,
} from './helpers/product-owner-guard'

void mock.module('next/headers', () => nextHeadersMock())
void mock.module('next/cache', () => ({ revalidatePath: mock(), revalidateTag: mock() }))

let guard: Guard
let productOwnerCookie: string
let bauherrCookie: string

beforeAll(async () => {
  guard = await setupGuard('po_guard_pages')
  ;({ productOwnerCookie, bauherrCookie } = guard)
})

afterAll(async () => {
  await teardownGuard(guard)
})

describe('pages', () => {
  const pages = Object.keys(pageModules).map((f) => ({
    file: f,
    route: f
      .slice((APP + '(app)/').length)
      .replace(/\/?page\.tsx$/, '')
      .replace(/^\(shell\)\/?/, ''),
  }))

  it('the list below decides every page', () => {
    expect(pages.length).toBeGreaterThanOrEqual(14)
    partition(
      'pages',
      pages.map((p) => p.route),
      Object.keys(PO_PAGES),
      BAUHERR_PAGES,
    )
    for (const p of Object.keys(OPEN_PAGES))
      expect(
        pages.map((x) => x.route),
        `OPEN_PAGES names a page that does not exist: ${p}`,
      ).toContain(p)
  })

  it('every page not listed answers a Product owner with a 404 when rendered', async () => {
    session.cookie = productOwnerCookie
    const params = Promise.resolve({ id: '1', number: '1', name: 'x' })
    for (const { file, route } of pages.filter((p) => !(p.route in OPEN_PAGES))) {
      let outcome = 'rendered'
      try {
        await (await pageModules[file]()).default({ params, searchParams: Promise.resolve({}) })
      } catch (e) {
        outcome = notFound(e) ? '404' : `threw ${String(e)}`
      }
      expect(outcome, `page /${route}`).toBe('404')
    }
  })

  it('the Requests page renders for a Product owner and a request outside the assignment is a 404', async () => {
    session.cookie = productOwnerCookie
    const requests = await pageModules[`${APP}(app)/(shell)/requests/page.tsx`]()
    await expect(requests.default({})).resolves.toBeTruthy()
    const one = await pageModules[`${APP}(app)/(shell)/requests/[id]/page.tsx`]()
    expect(await rejectionOf(one.default({ params: Promise.resolve({ id: '999999' }) }))).toSatisfy(notFound)
  })

  it('the Products of an account are only the assigned ones, none without an assignment', async () => {
    const { productsOf } = await import('../src/app/(app)/lib/requests')
    expect((await productsOf(guard.payload, guard.po.assignments)).map((p) => p.name)).toEqual(['a1'])
    expect(await productsOf(guard.payload, [])).toEqual([])
    expect(await productsOf(guard.payload, [{ workspace: 1, scope: 'products', products: [] }])).toEqual([])
  })

  it('a Bauherr gets a 404 on one request, and the Requests page lists their workspace', async () => {
    session.cookie = bauherrCookie
    const one = await pageModules[`${APP}(app)/(shell)/requests/[id]/page.tsx`]()
    expect(await rejectionOf(one.default({ params: Promise.resolve({ id: '1' }) }))).toSatisfy(notFound)
    const requests = await pageModules[`${APP}(app)/(shell)/requests/page.tsx`]()
    await expect(requests.default({})).resolves.toBeTruthy()
    session.cookie = productOwnerCookie
  })

  it('the same render as a Bauherr is not a 404 (control for the harness)', async () => {
    session.cookie = bauherrCookie
    const page = await pageModules[`${APP}(app)/(shell)/settings/products/page.tsx`]()
    await expect(page.default({ searchParams: Promise.resolve({}) })).resolves.toBeTruthy()
    session.cookie = productOwnerCookie
  })
})
