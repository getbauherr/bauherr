import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { pickUp } from './sort'
import { email } from './user'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

const enter = async (page: Page) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'lanes', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
  await page.goto('/')
  await page.waitForLoadState('networkidle')
}

const BRIEF_TITLE = 'Lane Brief waits'

const card = (page: Page, title: string) =>
  page.getByRole('listitem').filter({ has: page.getByRole('link', { name: title, exact: true }) })

const grip = (page: Page, title: string) =>
  card(page, title).getByRole('button', { name: new RegExp(`^Drag #\\d+ ${title}$`) })

const dropColumn = (page: Page, stage: string) => page.locator(`[data-drop-lane="${stage}"]`)

test('lanes without cards are chips above the board, not columns', async ({ page }) => {
  await enter(page)
  const board = page.getByRole('region', { name: 'Factory board' })
  await expect(board.getByRole('heading', { level: 2 })).toHaveText([/^Brief/, /^Build/])
  const chips = board.getByRole('list', { name: 'Empty stages' }).getByRole('listitem')
  await expect(chips).toHaveText([/^Intake\s*0$/, /^Verify\s*0$/, /^Ship\s*0$/, /^Done\s*0 this week$/])
  await expect(dropColumn(page, 'intake')).toHaveCount(0)
})

test('dragging a card turns every empty lane into a drop column that keeps the card in its stage', async ({ page }) => {
  await enter(page)
  await grip(page, BRIEF_TITLE).hover()
  await page.mouse.down()
  const from = (await grip(page, BRIEF_TITLE).boundingBox())!
  await page.mouse.move(from.x + from.width / 2, from.y + 40, { steps: 4 })
  for (const stage of ['intake', 'verify', 'ship', 'done']) await expect(dropColumn(page, stage)).toBeVisible()
  const target = (await dropColumn(page, 'verify').boundingBox())!
  await page.mouse.move(target.x + target.width / 2, target.y + target.height / 2, { steps: 12 })
  await expect(dropColumn(page, 'verify')).toHaveClass(/border-primary/)
  await page.mouse.up()
  await expect(page.getByText('A card stays in its stage', { exact: false }).first()).toBeVisible()
  await expect(dropColumn(page, 'verify')).toHaveCount(0)
  await expect(page.getByRole('region', { name: /^Brief/ }).getByRole('link', { name: BRIEF_TITLE })).toBeVisible()
})

test('picking a card up with the keyboard shows the empty lanes and Escape hides them', async ({ page }) => {
  await enter(page)
  await pickUp(page, grip(page, BRIEF_TITLE))
  await expect(dropColumn(page, 'intake')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dropColumn(page, 'intake')).toHaveCount(0)
})

test('the Filter popover filters and its chip removes the filter', async ({ page }) => {
  await enter(page)
  await page.getByRole('button', { name: /^Filter/ }).click()
  await page.getByRole('navigation', { name: 'Filter tickets' }).getByRole('link', { name: /^Agents working/ }).click()
  await expect(page).toHaveURL(/\?show=working$/)
  await page.keyboard.press('Escape')
  await expect(card(page, BRIEF_TITLE)).toHaveClass(/opacity-20/)
  await expect(card(page, 'Lane run with a plan')).not.toHaveClass(/opacity-20/)
  await page.getByRole('link', { name: 'Remove filter Agents working' }).click()
  await expect(page).not.toHaveURL(/show=/)
  await expect(card(page, BRIEF_TITLE)).not.toHaveClass(/opacity-20/)
})

test('a running card shows how far through the plan it is and the stage it came back from', async ({ page }) => {
  await enter(page)
  const running = card(page, 'Lane run with a plan')
  await expect(running.getByText('step 2 of 3')).toBeVisible()
  await expect(running.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '2')
  await expect(card(page, BRIEF_TITLE).getByRole('progressbar')).toHaveCount(0)
  await expect(card(page, 'Lane ticket sent back')).toContainText('back from Verify')
})

test('a silent run is a stale card and Restart queues it again', async ({ page }) => {
  await enter(page)
  const stale = card(page, 'Lane run gone silent')
  await expect(stale.getByText('Stale', { exact: true })).toBeVisible()
  await expect(stale).toContainText(/no sign of life for 1\d min/)
  await expect(card(page, 'Lane run with a plan').getByText('Stale')).toHaveCount(0)
  await stale.getByRole('button', { name: 'Restart' }).click()
  await expect(stale.getByText('Stale')).toHaveCount(0)
  await expect(stale.getByRole('button', { name: 'Restart' })).toHaveCount(0)
  await expect(stale.getByText('Queued')).toBeVisible()
})
