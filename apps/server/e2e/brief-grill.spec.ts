import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { inboxRow, openTicket, showInboxList } from './inbox'
import { email } from './user'

const signIn = async (page: Page) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'tickets', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
}

const enter = async (page: Page, base: string) => {
  await signIn(page)
  await openTicket(page, new RegExp(`${base} \\d`))
  await expect(page.getByRole('heading', { level: 1, name: new RegExp(`^${base} \\d$`) })).toBeVisible()
  return new URL(page.url()).pathname
}

const answer = (page: Page) => page.getByRole('button', { name: 'Answer', exact: true })

const approved = async (page: Page, path: string) => {
  const receipt = page.getByRole('status').filter({ hasText: 'Brief approved' })
  await expect(receipt).toBeVisible()
  await expect(receipt).toHaveCount(0, { timeout: 20_000 })
  await expect(async () => {
    await page.goto(path)
    const stages = page.getByRole('navigation', { name: 'Stage path' })
    await expect(stages.locator('[aria-current="step"]')).toContainText('Build', { timeout: 2_000 })
  }).toPass({ timeout: 40_000 })
}

test.describe('with the fake model', { tag: '@fake-forge' }, () => {
  test('the factory reacts to each answer, marks what it changed and asks until nothing is open', async ({ page }) => {
    const path = await enter(page, 'Brief refined with the factory')
    await expect(page.getByText('Question 1 of 1', { exact: true })).toBeVisible()
    await expect(page.getByRole('radio', { name: /^Approve Brief/ })).toHaveCount(0)

    const chat = page.getByRole('complementary', { name: 'Factory chat' })
    await chat.getByRole('button', { name: 'Plan step 1' }).click()
    await expect(page.locator('#ref-step1')).toHaveAttribute('data-focused', 'true')

    await answer(page).click()
    await expect(chat.getByText('Noted: Object storage. Adjusted the Brief to match.')).toBeVisible()
    await expect(page.locator('#ref-c3')).toContainText('and the page says where it is stored')
    await expect(page.locator('#ref-c3').getByText('changed by your answer')).toBeVisible()
    await expect(page.locator('#ref-c4')).toContainText('A failed export tells the owner why.')
    await expect(page.locator('#ref-c4').getByText('added by your answer')).toBeVisible()
    await expect(chat.getByText('2 open topics: scope, rollout')).toBeVisible()
    await chat.getByRole('button', { name: 'C3' }).click()
    await expect(page.locator('#ref-c3')).toHaveAttribute('data-focused', 'true')

    await expect(chat.getByRole('heading', { name: 'Ship to everyone at once, or behind a setting?' })).toBeVisible()
    await answer(page).click()
    await expect(page.locator('#ref-c3').getByText('changed by your answer')).toHaveCount(0)
    await expect(page.locator('#ref-out').getByText('added by your answer')).toBeVisible()

    await expect(chat.getByRole('heading', { name: 'Ship to everyone at once, or behind a setting?' })).toBeVisible()
    await answer(page).click()
    await expect(page.locator('#ref-step1')).toContainText('Stream the export to a temporary file.')
    await expect(page.getByText('removed by your answer')).toBeVisible()
    await expect(chat.getByText('Nothing open. Since the first draft: 2 added, 1 changed, 1 removed.')).toBeVisible()
    await expect(chat.getByText('Removed: Plan step 1')).toBeVisible()

    const approve = page.getByRole('radio', { name: /^Approve Brief \(Recommended\)/ })
    await expect(approve).toHaveAttribute('aria-checked', 'true')
    await answer(page).click()
    await approved(page, path)
  })

  test('a failed turn keeps the answer, offers Retry and the answer still counts', async ({ page }) => {
    const path = await enter(page, 'Brief whose refinement fails')
    const words = `FAIL_ONCE ${Date.now()}`
    await page.getByLabel('Your own answer text').fill(words)
    await answer(page).click()
    const chat = page.getByRole('complementary', { name: 'Factory chat' })
    await expect(chat.getByText(/The factory could not refine the Brief with your answer/)).toBeVisible()
    await expect(page.getByRole('radio', { name: /^Approve Brief/ })).toBeVisible()
    await page.reload()
    await expect(chat.getByText(/The factory could not refine the Brief with your answer/)).toBeVisible()

    await chat.getByRole('button', { name: 'Retry' }).first().click()
    await expect(chat.getByText(`Noted: ${words}. Adjusted the Brief to match.`)).toBeVisible()
    await expect(chat.getByText(/The factory could not refine/)).toHaveCount(0)
    await chat.getByRole('button', { name: 'Approve as it is' }).click()
    await approved(page, path)
  })

  test('a question as your own answer gets an answer before the next question', async ({ page }) => {
    await enter(page, 'Brief with a question for the factory')
    await page.getByLabel('Your own answer text').fill('What is the executor step?')
    await answer(page).click()
    const chat = page.getByRole('complementary', { name: 'Factory chat' })
    await expect(chat.getByText(/The executor step is the stage where a session carries out the plan/)).toBeVisible()
    await expect(chat.getByRole('heading', { name: 'Ship to everyone at once, or behind a setting?' })).toBeVisible()
  })

  test('without a connected model the factory says so once and recommends Send back', async ({ page }) => {
    await enter(page, 'Brief without a connected model')
    await page.getByLabel('Your own answer text').fill('NOT_CONNECTED What is the executor step?')
    await answer(page).click()
    const chat = page.getByRole('complementary', { name: 'Factory chat' })
    await expect(chat.getByText(/The factory cannot talk right now: no model is connected/)).toHaveCount(1)
    await expect(chat.getByText(/could not refine the Brief with your answer/)).toHaveCount(0)
    const words = 'NOT_CONNECTED What is the executor step?'
    await expect(chat.getByText(`${words} (your question, not answered yet)`)).toBeVisible()
    const headline = 'The factory could not work in 1 of your answers, so the Brief does not reflect it yet.'
    await expect(chat.getByText(headline)).toBeVisible()
    const sendBack = page.getByRole('radio', { name: /^Send back \(Recommended\)/ })
    await expect(sendBack).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByRole('radio', { name: /^Approve Brief \(Recommended\)/ })).toHaveCount(0)
    const head = 'The factory could not work these answers into the Brief. Rewrite it with all of them:'
    const note = `${head}\n- You asked, not answered yet: ${words}`
    await expect(chat.getByLabel('Say what should change')).toHaveValue(note)
    await expect(chat.getByRole('button', { name: 'Retry' })).toHaveCount(2)
  })

  test('a comment on a mockup pin reaches the factory, which answers with a new version of the mockup', async ({
    page,
  }) => {
    const path = await enter(page, 'Brief with a page to pin comments on')
    const caption = 'Export page, progress while a large export runs'
    const chat = page.getByRole('complementary', { name: 'Factory chat' })
    await page.getByRole('button', { name: caption }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.frameLocator('iframe').getByText('Exporting, about 3 minutes left')).toBeVisible()
    await expect(dialog.frameLocator('iframe').getByText('Link goes to you@example.com')).toHaveCount(0)
    await dialog.getByRole('button', { name: 'Comment on the mockup: click a part' }).click()
    const words = `Which address does the link go to? ${Date.now()}`
    await dialog.getByRole('textbox', { name: 'Comment' }).fill(words)
    await dialog.getByRole('button', { name: 'Send to the factory' }).click()
    await expect(dialog).toHaveCount(0)

    await expect(chat.getByText(words)).toBeVisible()
    await expect(chat.getByText('Updated the mockup: a line under the progress bar names the address.')).toBeVisible()
    await chat.getByRole('button', { name: 'Mockup, pin 1' }).first().click()
    await expect(page.locator('#ref-mockups')).toHaveAttribute('data-focused', 'true')
    await expect(page.locator('#ref-mockups').getByText('changed by your answer')).toBeVisible()

    await page.getByRole('button', { name: caption }).click()
    const newest = page.getByRole('dialog').frameLocator('iframe')
    await expect(newest.getByText('Link goes to you@example.com')).toBeVisible()
    await page.keyboard.press('Escape')
    await chat.getByRole('button', { name: 'Approve as it is' }).click()
    await approved(page, path)
  })
})

test('Drop ticket discards a Brief without answering its questions', async ({ page }) => {
  const path = await enter(page, 'Brief to discard unanswered')
  const title = await page.getByRole('heading', { level: 1 }).innerText()
  await expect(page.getByText('Question 1 of 1', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Drop ticket' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('radio', { name: /^Discard/ }).click()
  await dialog.getByLabel('Reason').fill('Not for us')
  await dialog.getByRole('button', { name: 'Discard ticket' }).click()
  await expect(dialog).toHaveCount(0)
  await page.goto(`${path}?tab=activity`)
  await expect(page.getByText('The owner discarded the ticket: Not for us')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Drop ticket' })).toHaveCount(0)
  await page.goto('/inbox')
  await showInboxList(page)
  await expect(inboxRow(page, title)).toHaveCount(0)
})
