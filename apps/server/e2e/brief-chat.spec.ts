import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { inboxRow, openTicket } from './inbox'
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
  'a Brief is opened from the Inbox, answered one question at a time next to the Brief and then approved',
  { tag: '@fake-forge' },
  async ({ page }) => {
    await signIn(page)
    const title = /Brief answered one question at a time \d/
    await page.goto('/inbox')
    await inboxRow(page, title).getByRole('link').click()
    await expect(page).toHaveURL(/\/tickets\/\d+$/)
    const ticket = new URL(page.url()).pathname
    const tabs = page.getByRole('navigation', { name: 'Ticket tabs' })
    await expect(tabs.getByRole('link', { name: /^Brief/ })).toHaveAttribute('aria-current', 'page')
    await expect(tabs.getByRole('link', { name: 'Brief Waits on you' })).toBeVisible()
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
    await expect(page.getByRole('heading', { name: 'Goal', exact: true })).toBeVisible()
    await expect(page.getByText('Question 1 of 2', { exact: true })).toBeVisible()
    await expect(page.getByRole('radio', { name: /^Approve Brief/ })).toHaveCount(0)

    await page.getByRole('radio', { name: /^Disk/ }).click()
    await page.getByRole('button', { name: 'Answer', exact: true }).click()
    await expect(page.getByText('You chose:')).toBeVisible()
    await expect(page.getByText('Your decisions (1/2)')).toBeVisible()
    await expect(page.getByRole('radio', { name: /^Approve Brief/ })).toHaveCount(0)

    await expect(page.getByText('Question 2 of 2', { exact: true })).toBeVisible()
    await page.getByLabel('Your own answer text').fill(OWN)
    await page.getByRole('button', { name: 'Answer', exact: true }).click()
    await expect(page.getByText('Your answer:')).toBeVisible()
    await expect(page.getByText('Your decisions (2/2)')).toBeVisible()

    const approve = page.getByRole('radio', { name: /^Approve Brief \(Recommended\)/ })
    await expect(approve).toHaveAttribute('aria-checked', 'true')
    await page.getByRole('button', { name: 'Answer', exact: true }).click()
    await expect(async () => {
      await page.goto(ticket)
      await expect(page.getByRole('navigation', { name: 'Stage path' }).locator('[aria-current="step"]')).toContainText(
        'Build',
        { timeout: 2_000 },
      )
    }).toPass({ timeout: 40_000 })
    await page.goto(`${ticket}?tab=brief`)
    await expect(page.getByRole('listitem').filter({ hasText: 'Stream the file' })).toContainText('Disk by you')
    await expect(page.getByRole('listitem').filter({ hasText: 'Name the export file' })).toContainText(OWN)
  },
)

test('your own answer on the final card goes to the factory and leaves the decision open', async ({ page }) => {
  await signIn(page)
  await openTicket(page, /Brief to answer in own words \d/)
  await page.getByRole('radio', { name: /^Disk/ }).click()
  await page.getByRole('button', { name: 'Answer', exact: true }).click()
  const approve = page.getByRole('radio', { name: /^Approve Brief/ })
  await expect(approve).toBeVisible()
  const words = `Please also name the migration step ${Date.now()}`
  await page.getByLabel('Your own answer text').fill(words)
  await page.getByRole('button', { name: 'Answer', exact: true }).click()
  await expect(page.getByText(words).first()).toBeVisible()
  await expect(page.getByLabel('Words for the agent')).toHaveValue(words)
  await expect(approve).toBeVisible()
  await expect(page.getByRole('navigation', { name: 'Stage path' }).locator('[aria-current="step"]')).toContainText(
    'Brief',
  )
})
