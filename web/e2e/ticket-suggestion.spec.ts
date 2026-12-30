import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { openTicket } from './inbox'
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
}

test(
  'a suggested drop is preselected with its criteria ticked and drops on one click',
  { tag: '@fake-forge' },
  async ({ page }) => {
    await signIn(page)
    await openTicket(page, /Verify question with a suggested drop/)
    const drop = page.getByRole('radio', { name: /Drop criteria \(Recommended\)/ })
    await expect(drop).toHaveAttribute('aria-checked', 'true')
    const criteria = page.getByRole('group', { name: 'Criteria to drop' })
    await expect(criteria.getByRole('checkbox', { name: /c1/ })).not.toBeChecked()
    await expect(criteria.getByRole('checkbox', { name: /c2/ })).toBeChecked()
    await expect(criteria.getByRole('checkbox', { name: /c3/ })).toBeChecked()
    await page.getByRole('button', { name: 'Answer', exact: true }).click()
    await expect(page.getByRole('status').filter({ hasText: 'Dropped c2, c3' })).toBeVisible()
  },
)
