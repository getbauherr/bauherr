import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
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
  await page.goto('/inbox')
  await expect(page.getByRole('heading', { level: 1, name: 'Inbox' })).toBeVisible()
  await expect(rows(page).first()).toBeVisible()
  await page.waitForLoadState('networkidle')
}

const rows = (page: Page) => page.locator('[data-inbox-row]')
const current = (page: Page) => page.locator('[data-inbox-row] [aria-current="true"]')
const currentId = (page: Page) =>
  rows(page).filter({ has: page.locator('[aria-current="true"]') }).first().getAttribute('data-inbox-row')

test('the Inbox lists only what waits on you, with what waits, and starts on the first row', async ({ page }) => {
  await signIn(page)
  await expect(page.getByRole('heading', { level: 2 })).toHaveCount(0)
  await expect(page.getByText(/\d+ wait on you/)).toBeVisible()
  await expect(page.getByText('Build with reported steps')).toHaveCount(0)
  const first = rows(page).first()
  await expect(first.locator('[data-slot="badge"]')).toHaveText(/^(Brief|Result|Question|Failed)$/)
  await expect(first.getByRole('link')).toHaveAttribute('href', /^\/tickets\/\d+$/)
  await expect(current(page)).toHaveCount(1)
  expect(await currentId(page)).toBe(await first.getAttribute('data-inbox-row'))
})

test('j and k move the selection and stop at the ends', async ({ page }) => {
  await signIn(page)
  const first = await currentId(page)
  await page.keyboard.press('k')
  expect(await currentId(page)).toBe(first)
  await page.keyboard.press('j')
  await expect.poll(() => currentId(page)).not.toBe(first)
  await page.keyboard.press('k')
  await expect.poll(() => currentId(page)).toBe(first)
})

test('Enter opens the selected ticket on its waiting stage', async ({ page }) => {
  await signIn(page)
  await page.keyboard.press('j')
  const id = await currentId(page)
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/tickets/${id}$`))
  const stages = page.getByRole('navigation', { name: 'Ticket stages' })
  await expect(stages.getByRole('link').filter({ hasText: 'Waits on you' })).toHaveAttribute('aria-current', 'page')
})

test('a click on a row opens the ticket', async ({ page }) => {
  await signIn(page)
  const link = rows(page).first().getByRole('link')
  const href = await link.getAttribute('href')
  await link.click()
  await expect(page).toHaveURL(new RegExp(`${href}$`))
})

test('/ focuses the composer of the ticket and the keys do nothing while typing', async ({ page }) => {
  await signIn(page)
  await rows(page).filter({ hasNotText: 'Session' }).first().getByRole('link').click()
  await expect(page).toHaveURL(/\/tickets\/\d+$/)
  const composer = page.locator('.aui-composer-input')
  await expect(composer).toBeVisible()
  await expect(async () => {
    await page.keyboard.press('/')
    await expect(composer).toBeFocused({ timeout: 500 })
  }).toPass()
  await page.keyboard.type('jk')
  await expect(composer).toHaveValue('jk')
})

test('the keys do nothing while a dialog is open', async ({ page }) => {
  await signIn(page)
  const opened = await currentId(page)
  await page.keyboard.press('Control+k')
  const palette = page.getByRole('dialog', { name: 'Command palette' })
  await expect(palette).toBeVisible()
  await page.keyboard.press('j')
  await expect(palette.locator('input')).toHaveValue('j')
  await page.keyboard.press('Escape')
  expect(await currentId(page)).toBe(opened)
})
