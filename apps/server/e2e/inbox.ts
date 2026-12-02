import { expect, type Page } from '@playwright/test'

export const inboxRow = (page: Page, title: string | RegExp) =>
  page.locator('[data-inbox-row]').filter({ hasText: title }).first()

export const showInboxList = async (page: Page): Promise<void> => {
  const rows = page.locator('[data-inbox-row]')
  const back = page.getByRole('button', { name: 'Back to Inbox' })
  await expect(rows.first().or(back)).toBeVisible()
  await expect(async () => {
    if (await rows.first().isVisible()) return
    await back.click({ timeout: 2_000 })
    await expect(rows.first()).toBeVisible({ timeout: 2_000 })
  }).toPass()
}

export const inboxHref = async (page: Page, title: string | RegExp): Promise<string> => {
  await page.goto('/inbox')
  await showInboxList(page)
  const href = await inboxRow(page, title).locator('a[href^="/tickets/"]').first().getAttribute('href')
  if (href === null) throw new Error(`No Inbox row titled ${String(title)}`)
  return href
}

export const openFromInbox = async (page: Page, title: string | RegExp): Promise<void> => {
  await page.goto(await inboxHref(page, title))
}
