import { expect, type Page } from '@playwright/test'

export const inboxRow = (page: Page, title: string | RegExp) =>
  page.locator('[data-inbox-row]').filter({ hasText: title }).first()

export const showInboxList = async (page: Page): Promise<void> => {
  await expect(page.getByRole('heading', { level: 1, name: 'Inbox' })).toBeVisible()
  await expect(page.locator('[data-inbox-row]').first()).toBeVisible()
}

const pathOf = (href: string | null, title: string | RegExp): string => {
  if (href === null) throw new Error(`No ticket titled ${String(title)}`)
  return new URL(href, 'http://localhost').pathname
}

export const ticketHref = async (page: Page, title: string | RegExp): Promise<string> => {
  await page.goto('/inbox')
  await expect(page.getByRole('heading', { level: 1, name: 'Inbox' })).toBeVisible()
  const row = inboxRow(page, title)
  if ((await row.count()) > 0) return pathOf(await row.getByRole('link').getAttribute('href'), title)
  await page.goto('/')
  const link = page.getByRole('link', { name: title }).first()
  await expect(link).toBeVisible()
  return pathOf(await link.getAttribute('href'), title)
}

export const openTicket = async (page: Page, title: string | RegExp): Promise<void> => {
  await page.goto(await ticketHref(page, title))
}
