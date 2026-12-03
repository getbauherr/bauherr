import { expect, test } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { email } from './user'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

test('the hold strip copies the prompt for the role that is missing', async ({ page }) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(url).origin })
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'factory', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
  await page.goto('/')
  const strip = page.getByRole('region', { name: 'Holding up work' })
  await strip.getByRole('button', { name: 'Copy prompt for verifier' }).click()
  await expect(strip.getByRole('button', { name: 'Copied' })).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    'Connect to bauherr as verifier and work the queue.',
  )
  await expect(strip.getByRole('link', { name: 'First time? Set up the connection' }).first()).toHaveAttribute(
    'href',
    '/settings/api-key',
  )
})
