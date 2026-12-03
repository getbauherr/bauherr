import { expect, test, type Locator, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { ticketHref } from './inbox'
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

const say = async (page: Page, text: string) => {
  const composer = page.locator('.aui-composer-input:visible')
  await composer.fill(text)
  await composer.press('Enter')
}

const CHAT = '#chat:visible'

const thread = (page: Page) => page.locator(`${CHAT} [role=log]`)

const follows = async (later: Locator, earlier: Locator) =>
  later.evaluate(
    (node, other) => Boolean(other!.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING),
    await earlier.elementHandle(),
  )

const overflowOf = (page: Page) =>
  page.locator(`${CHAT} [data-slot$=thread-viewport]`).evaluate((node) => getComputedStyle(node).overflowY)

test(
  'sending leaves the window where it is, the message lands last and the reply shows without a reload',
  { tag: '@fake-forge' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 })
    await signIn(page)
    await page.goto(await ticketHref(page, /Question to steer from the composer 2/))
    const card = page.locator('[data-open-decision]:visible')
    await expect(card).toBeVisible()
    await expect(page.locator(CHAT)).toHaveCSS('position', 'sticky')
    expect(await overflowOf(page)).toBe('scroll')
    await expect(page.locator('.aui-composer-input:visible')).toBeInViewport()
    await page.evaluate(() => window.scrollTo(0, 120))
    const scrolled = await page.evaluate(() => window.scrollY)
    const text = `Why was this asked ${Date.now()}?`
    const replies = thread(page).getByText('Because the first answer was a draft.')
    const had = await replies.count()
    await say(page, text)
    await expect(replies).toHaveCount(had + 1)
    const reply = replies.last()
    await expect(reply).toBeVisible()
    expect(await page.evaluate(() => window.scrollY)).toBe(scrolled)
    const sent = thread(page).getByText(text)
    expect(await follows(sent, card)).toBe(true)
    expect(await follows(reply, sent)).toBe(true)
    await expect(card).toHaveCount(1)
  },
)

test(
  'the Open chip shows only while the open card is out of the chat, and jumps back to it',
  { tag: '@fake-forge' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 })
    await signIn(page)
    await page.goto(await ticketHref(page, /Question to steer from the composer 3/))
    const card = page.locator('[data-open-decision]:visible')
    const chip = page.getByRole('button', { name: /^Open: .*Jump$/ })
    await expect(card).toBeVisible()
    await page.locator(`${CHAT} [data-slot$=thread-viewport]`).evaluate((node) => node.scrollTo(0, 0))
    await expect(card).toBeInViewport()
    await expect(chip).toHaveCount(0)
    for (let n = 0; n < 5; n++) {
      const had = await thread(page).getByText('Because the first answer was a draft.').count()
      await say(page, `Why was this asked ${Date.now()}?`)
      await expect(thread(page).getByText('Because the first answer was a draft.')).toHaveCount(had + 1)
    }
    await expect(card).not.toBeInViewport()
    await expect(chip).toBeVisible()
    await chip.click()
    await expect(card).toBeInViewport()
    await expect(chip).toHaveCount(0)
  },
)

test('on a phone the chat stays below the document in normal page flow', { tag: '@fake-forge' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await signIn(page)
  await page.goto(await ticketHref(page, /Question to steer from the composer 3/))
  await expect(page.locator('[data-open-decision]:visible')).toBeVisible()
  await expect(page.locator(CHAT)).toHaveCSS('position', 'static')
  expect(await overflowOf(page)).toBe('visible')
})
