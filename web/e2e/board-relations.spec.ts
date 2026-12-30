import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { email } from './user'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

const enter = async (page: Page, path: string) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'relations', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
  await page.goto(path)
}

const card = (page: Page, title: string) =>
  page.getByRole('listitem').filter({ has: page.getByRole('link', { name: title, exact: true }) })

test('a blocking ticket shows Blocks with every ticket down the chain', async ({ page }) => {
  await enter(page, '/')
  const head = card(page, 'Chain head')
  await expect(head.getByRole('button', { name: 'Blocks 2' })).toBeVisible()
  await expect(card(page, 'Chain middle').getByRole('button', { name: 'Blocks 1' })).toBeVisible()
  await expect(card(page, 'Chain tail').getByRole('button', { name: /^Blocks/ })).toHaveCount(0)
})

test('without a filter a blocking ticket sorts above an unrelated card in its stage', async ({ page }) => {
  await enter(page, '/')
  const middle = card(page, 'Chain middle')
  await expect(middle).toBeVisible()
  const stage = page.getByRole('list').filter({ has: middle })
  const titles = await stage.last().getByRole('listitem').getByRole('link').allInnerTexts()
  expect(titles.indexOf('Chain middle')).toBeLessThan(titles.indexOf('Early bystander'))
})

test('a blocked ticket is marked blocked, a parent shows its part count', async ({ page }) => {
  await enter(page, '/')
  const middle = card(page, 'Chain middle')
  await expect(middle.locator('[data-blocked]')).toHaveCount(1)
  await expect(card(page, 'Chain head').locator('[data-blocked]')).toHaveCount(0)
  await expect(card(page, 'Parent epic').getByRole('button', { name: /^Parts 4/ })).toBeVisible()
})

test('selecting a card outlines its related cards with a word and dims the rest, Esc ends it', async ({ page }) => {
  await enter(page, '/')
  await card(page, 'Chain middle').getByRole('button', { name: /related tickets of/ }).click()
  await expect(card(page, 'Chain head').getByText('Blocks this')).toBeVisible()
  await expect(card(page, 'Chain tail').getByText('Blocked by this')).toBeVisible()
  await expect(card(page, 'Parent epic').locator('[data-rel=dim]')).toHaveCount(1)
  await page.keyboard.press('Escape')
  await expect(page.locator('[data-rel]')).toHaveCount(0)
  await expect(page.getByText('Blocks this')).toHaveCount(0)
  await card(page, 'Parent epic').getByRole('button', { name: /related tickets of/ }).click()
  await expect(card(page, 'Part open one').getByText('Part of')).toBeVisible()
})

test('the Blocking others and Blocked filters show only those tickets', async ({ page }) => {
  await enter(page, '/')
  const filters = async () => {
    const nav = page.getByRole('navigation', { name: 'Filter tickets' })
    if (!(await nav.isVisible())) await page.getByRole('button', { name: /^Filter/ }).click()
    return nav
  }
  await (await filters()).getByRole('link', { name: /^Blocking others/ }).click()
  await expect(page).toHaveURL(/relation=blocking$/)
  await expect(card(page, 'Chain head')).toBeVisible()
  await expect(card(page, 'Chain tail')).toHaveCount(0)
  await (await filters()).getByRole('link', { name: /^Blocked/ }).click()
  await expect(page).toHaveURL(/relation=blocked$/)
  await expect(card(page, 'Chain tail')).toBeVisible()
  await expect(card(page, 'Chain head')).toHaveCount(0)
})

test('Group by parent shows each parent as a band with its parts done', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 1280, height: 900 })
  await enter(page, '/')
  await page.getByRole('button', { name: /^Filter/ }).click()
  await page.getByRole('navigation', { name: 'Filter tickets' }).getByRole('link', { name: 'Group by parent' }).click()
  await expect(page).toHaveURL(/group=parent$/)
  const band = page.getByRole('region', { name: /Parent epic/ })
  await expect(band).toContainText('2/4 parts done')
  await expect(band.getByRole('link', { name: 'Part open one' })).toBeVisible()
  await expect(page.getByRole('region', { name: 'No parent' }).getByRole('link', { name: 'Chain head' })).toBeVisible()
  await page.screenshot({ path: testInfo.outputPath('group-by-parent-1280.png'), fullPage: true })
})
