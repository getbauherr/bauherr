import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { inboxHref, inboxRow } from './inbox'
import { email } from './user'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

const signIn = async (page: Page) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'tickets', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
  const href = await inboxHref(page, STEADY)
  await page.goto(href.replace('/tickets/', '/inbox?t='))
  await expect(page.getByRole('heading', { level: 1, name: 'Inbox' })).toBeVisible()
  await expect(rows(page).first()).toBeVisible()
  await page.waitForLoadState('networkidle')
}

const STEADY = /Question to read/

const rows = (page: Page) => page.locator('[data-inbox-row]')
const current = (page: Page) => page.locator('[data-inbox-row] [aria-current="true"]')

const idOf = (url: string) => new URL(url).searchParams.get('t')

test('j and k move the selection through the URL', async ({ page }) => {
  await signIn(page)
  await expect(current(page)).toHaveCount(1)
  const first = idOf(page.url())
  await page.keyboard.press('j')
  await expect.poll(() => idOf(page.url())).not.toBe(first)
  await page.keyboard.press('k')
  await expect.poll(() => idOf(page.url())).toBe(first)
})

test('the selected ticket stays in the URL after a reload', async ({ page }) => {
  await signIn(page)
  const id = idOf(page.url())
  await page.reload()
  await expect(page).toHaveURL(new RegExp(`t=${id}$`))
  await expect(inboxRow(page, STEADY).getByRole('button')).toHaveAttribute('aria-current', 'true')
})

test('the open ticket link of a row goes to the ticket page', async ({ page }) => {
  await signIn(page)
  const link = inboxRow(page, STEADY).locator('a[href^="/tickets/"]')
  const href = await link.getAttribute('href')
  await link.click({ force: true })
  await expect(page).toHaveURL(new RegExp(`${href}$`))
})

test('/ focuses the composer and the keys do nothing while typing', async ({ page }) => {
  await signIn(page)
  const opened = idOf(page.url())
  await page.keyboard.press('/')
  const composer = page.locator('.aui-composer-input')
  await expect(composer).toBeFocused()
  await page.keyboard.type('jk')
  await expect(composer).toHaveValue('jk')
  expect(idOf(page.url())).toBe(opened)
})

test('the keys do nothing while a dialog is open', async ({ page }) => {
  await signIn(page)
  const opened = idOf(page.url())
  await page.keyboard.press('Control+k')
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  await expect(palette).toBeVisible()
  await page.keyboard.press('j')
  await expect(palette.locator('input')).toHaveValue('j')
  expect(idOf(page.url())).toBe(opened)
})
