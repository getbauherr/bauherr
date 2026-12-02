import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { inboxHref } from './inbox'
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

const OWN = 'Name it after the customer.'

test(
  'a Brief is answered one question at a time next to the Brief and then approved',
  { tag: '@fake-forge' },
  async ({ page }) => {
    await signIn(page)
    const href = await inboxHref(page, /Brief answered one question at a time \d/)
    const ticket = href.replace('/tickets/', '')
    await page.goto(`/inbox?t=${ticket}`)
    const title = /Brief answered one question at a time \d/
    await expect(page.getByRole('heading', { level: 2, name: title })).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Goal', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Back to Inbox' })).toBeVisible()
    await expect(page.getByText('Question 1 of 2', { exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Approve Brief' })).toHaveCount(0)

    await page.getByRole('radio', { name: /^Disk/ }).click()
    await page.getByRole('button', { name: 'Answer', exact: true }).click()
    await expect(page.getByText('You chose:')).toBeVisible()
    await expect(page.getByText('Your decisions (1/2)')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Approve Brief' })).toHaveCount(0)

    await expect(page.getByText('Question 2 of 2', { exact: true })).toBeVisible()
    await page.getByLabel('Your own answer text').fill(OWN)
    await page.getByRole('button', { name: 'Answer', exact: true }).click()
    await expect(page.getByText('Your answer:')).toBeVisible()
    await expect(page.getByText('Your decisions (2/2)')).toBeVisible()

    await page.getByRole('button', { name: 'Approve Brief' }).click()
    await expect(async () => {
      await page.goto(`/tickets/${ticket}`)
      await expect(page.getByRole('navigation', { name: 'Stage path' }).locator('[aria-current="step"]')).toContainText(
        'Build',
        { timeout: 2_000 },
      )
    }).toPass({ timeout: 40_000 })
    await page.goto(`/tickets/${ticket}?tab=brief`)
    await expect(page.getByRole('listitem').filter({ hasText: 'Stream the file' })).toContainText('Disk by you')
    await expect(page.getByRole('listitem').filter({ hasText: 'Name the export file' })).toContainText(OWN)
  },
)
