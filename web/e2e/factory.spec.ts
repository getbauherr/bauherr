import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { showInboxList } from './inbox'
import { email } from './user'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

const enter = async (page: Page, path: string, workspace = 'factory') => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: workspace, url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
  await page.goto(path)
}

const STAGES = ['Intake', 'Brief', 'Build', 'Verify', 'Ship', 'Done'].map((name) => new RegExp(`^${name}`))
const TICKET = /^\/tickets\/\d+$/
const filters = async (page: Page) => {
  const nav = page.getByRole('navigation', { name: 'Filter tickets' })
  if (!(await nav.isVisible())) await page.getByRole('button', { name: /^Filter/ }).click()
  return nav
}

const card = (page: Page, title: string) =>
  page.getByRole('listitem').filter({ has: page.getByRole('link', { name: title }) })

test('the Factory view shows the six stages with their cards', async ({ page }) => {
  await enter(page, '/')
  await expect(page.getByRole('heading', { level: 1, name: 'Factory' })).toBeVisible()
  const board = page.getByRole('region', { name: 'Factory board' })
  await expect(board.getByRole('heading', { level: 2 })).toHaveText(STAGES)
  const ship = board.getByRole('region', { name: 'Ship' })
  await expect(ship.getByRole('link', { name: 'Add target-year check' })).toHaveAttribute('href', TICKET)
  await expect(ship.getByText('Ready', { exact: true })).toBeVisible()
  const brief = board.getByRole('region', { name: 'Brief' })
  await expect(brief.getByRole('link', { name: 'Export fails for large files' })).toBeVisible()
  const done = board.getByRole('region', { name: /^Done/ })
  await expect(done.getByRole('link', { name: 'Fix date format' })).toBeVisible()
  const all = (await filters(page)).getByRole('link', { name: /^All/ })
  await expect(all).toHaveAttribute('aria-current', 'true')
})

test('the board never scrolls the page sideways at any width', async ({ page }) => {
  const overflow = () => page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)
  await enter(page, '/')
  await expect(page.getByRole('region', { name: 'Ship' })).toBeVisible()
  expect(await overflow()).toBeLessThanOrEqual(0)
  await page.setViewportSize({ width: 2000, height: 900 })
  const board = page.getByRole('region', { name: 'Factory board' })
  await expect(board.getByRole('heading', { level: 2 })).toHaveText(STAGES)
  expect(await overflow()).toBeLessThanOrEqual(0)
})

test('a filter marks the URL and dims the cards that do not match', async ({ page }) => {
  await enter(page, '/')
  await (await filters(page)).getByRole('link', { name: /^Waiting on you/ }).click()
  await expect(page).toHaveURL(/\?show=you$/)
  await expect(page.getByRole('link', { name: 'Remove filter Waiting on you' })).toBeVisible()
  const mine = (await filters(page)).getByRole('link', { name: /^Waiting on you/ })
  await expect(mine).toHaveAttribute('aria-current', 'true')
  await expect(card(page, 'Rename report columns')).toHaveClass(/opacity-20/)
  await expect(card(page, 'Add target-year check')).not.toHaveClass(/opacity-20/)
  await expect(card(page, 'Import skips empty rows')).not.toHaveClass(/opacity-20/)
})

test('the Inbox lists the tickets waiting on the owner and nothing else', async ({ page }) => {
  await enter(page, '/inbox')
  await showInboxList(page)
  const rows = page.locator('[data-inbox-row]')
  for (const title of ['Export fails for large files', 'Add target-year check']) {
    const link = rows.filter({ hasText: title }).getByRole('link')
    await expect(link).toHaveAttribute('href', TICKET)
  }
  await expect(rows.filter({ hasText: 'Export fails for large files' }).locator('[data-slot="badge"]')).toHaveText(
    'Brief',
  )
  await expect(rows.filter({ hasText: 'Add target-year check' }).locator('[data-slot="badge"]')).toHaveText('Result')
  await expect(rows.filter({ hasText: 'Import skips empty rows' }).locator('[data-slot="badge"]')).toHaveText('Failed')
  await expect(rows.filter({ hasText: 'Rename report columns' })).toHaveCount(0)
  await expect(rows.filter({ hasText: 'Fix date format' })).toHaveCount(0)
  await expect(page.getByRole('heading', { level: 2 })).toHaveCount(0)
})

test('the Factory view counts Someday ideas per Product and links to the forge issue list', async ({ page }) => {
  await enter(page, '/', 'someday')
  const links = page.getByRole('link', { name: 'Someday: 2' })
  await expect(links).toHaveCount(2)
  await expect(links.nth(0)).toHaveAttribute(
    'href',
    'https://github.com/someday/hub/issues?q=is:open+label:bauherr:someday',
  )
  await expect(links.nth(1)).toHaveAttribute(
    'href',
    'https://git.example.com/someday/lab/-/issues?label_name[]=bauherr:someday',
  )
})
