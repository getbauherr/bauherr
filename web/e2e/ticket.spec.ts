import { expect, test, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { email } from './user'
import { inboxRow, openTicket, showInboxList } from './inbox'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

const heading = (page: Page, title: string) => page.getByRole('heading', { name: title, exact: true })

const relationsSection = (page: Page, title: string) =>
  page.locator('section:not([aria-label="Relations"])').filter({ has: heading(page, title) })

const STALE = 'The ticket moved while this was open. Reload to see where it is now.'

const signIn = async (page: Page) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'tickets', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
}

const open = async (page: Page, title: string) => {
  await openTicket(page, new RegExp(title))
  await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
  return new URL(page.url()).pathname
}

const answer = (page: Page) => page.getByRole('button', { name: 'Answer', exact: true })

const receipt = (page: Page, text: string) =>
  page.getByRole('status').filter({ hasText: text }).filter({ hasNotText: 'Nothing to do' })

const decided = async (page: Page, text: string) => {
  await answer(page).click()
  await expect(receipt(page, text)).toBeVisible()
  await expect(receipt(page, text)).toHaveCount(0, { timeout: 20_000 })
}

const onActivity = async (page: Page, path: string, text: string) => {
  await page.goto(`${path}?tab=activity`)
  await page.getByText(/^Ticket history/).click()
  await expect(page.getByLabel('Ticket timeline').getByText(text)).toBeVisible()
}

const enter = async (page: Page, title: string) => {
  await signIn(page)
  return open(page, title)
}

const enterOpen = async (page: Page, base: string) => {
  await signIn(page)
  await openTicket(page, new RegExp(`${base} \\d`))
  await expect(page.getByRole('heading', { level: 1, name: new RegExp(`^${base} \\d$`) })).toBeVisible()
  return new URL(page.url()).pathname
}

test(
  'approving a Brief stores the chosen option and the ticket moves on to Build',
  { tag: '@fake-forge' },
  async ({ page }) => {
    const path = await enterOpen(page, 'Brief with a decision to approve')
    await page.getByRole('radio', { name: /^Disk/ }).click()
    await answer(page).click()
    await expect(page.getByText('Nothing open. The Brief stands as drafted.')).toBeVisible()
    await expect(page.getByRole('radio', { name: /^Approve Brief \(Recommended\)/ })).toHaveAttribute(
      'aria-checked',
      'true',
    )
    await decided(page, 'Brief approved')
    const stages = page.getByRole('navigation', { name: 'Ticket stages' })
    await expect(stages.locator('[data-current]')).toContainText('Build')
    await page.goto(`${path}?tab=brief`)
    await expect(page.getByText('Stream the file to disk or to object storage?')).toBeVisible()
    await expect(page.getByRole('listitem').filter({ hasText: 'Stream the file' })).toContainText('Disk by you')
  },
)

test('a Brief lists the relations the factory proposes, each with a remove cross', async ({ page }) => {
  await enterOpen(page, 'Brief with proposed relations')
  const proposed = relationsSection(page, 'Proposed relations')
  await expect(proposed.getByRole('listitem')).toHaveCount(2)
  await expect(proposed.getByRole('listitem').first()).toContainText('Blocked by')
  await expect(proposed.getByRole('listitem').first()).toContainText('(The export needs its storage first.)')
  await expect(proposed.getByRole('listitem').last()).toContainText('Part of')
  await expect(proposed.getByRole('button', { name: /^Remove:/ })).toHaveCount(2)
})

test('removing one proposed relation before approving keeps only the other', async ({ page }) => {
  const path = await enterOpen(page, 'Brief with proposed relations')
  await page.getByRole('button', { name: /^Remove: Blocked by/ }).click()
  await expect(relationsSection(page, 'Proposed relations').getByRole('listitem')).toHaveCount(1)
  await decided(page, 'Brief approved')
  await page.goto(`${path}?tab=brief`)
  const kept = relationsSection(page, 'Relations')
  await expect(kept.getByRole('listitem')).toHaveCount(1)
  await expect(kept).toContainText('Part of')
  await expect(kept).not.toContainText('Blocked by')
})

test('sending a Result back asks for a comment in the card and records it', async ({ page }) => {
  const path = await enterOpen(page, 'Result to send back')
  await page.getByRole('radio', { name: /^Send back/ }).click()
  await expect(answer(page)).toBeDisabled()
  await page.getByLabel('Say what should change').fill('Add a test for the empty file.')
  await decided(page, 'Sent back')
  await onActivity(page, path, 'The owner sent the Result back: Add a test for the empty file.')
})

test('accepting a Result ends the ticket', async ({ page }) => {
  const path = await enterOpen(page, 'Result to accept')
  await expect(page.getByRole('radio', { name: /^Accept \(Recommended\)/ })).toHaveAttribute('aria-checked', 'true')
  await decided(page, 'Accepted')
  await page.goto(`${path}?tab=activity`)
  await expect(page.getByRole('status').filter({ hasText: 'The Result was accepted' })).toBeVisible()
})

test('answering a question from the agent records the chosen option', async ({ page }) => {
  const path = await enterOpen(page, 'Question from the agent')
  await expect(page.getByRole('heading', { name: 'Which storage should the export use?' })).toBeVisible()
  await page.getByRole('radio', { name: 'Object storage' }).click()
  await answer(page).click()
  await expect(receipt(page, 'Object storage')).toBeVisible()
  await expect(async () => {
    await page.goto(`${path}?tab=activity`)
    await page.getByText(/^Ticket history/).click()
    await expect(page.getByRole('main').getByText('The owner answered: Object storage').first()).toBeVisible({
      timeout: 2_000,
    })
  }).toPass({ timeout: 40_000 })
})

test('a parked ticket names its need and offers Resume and Discard', async ({ page }) => {
  await signIn(page)
  await openTicket(page, /Build parked on a missing Connection/)
  await expect(page.getByText('Parked: AWS Connection')).toBeVisible()
  await expect(page.getByRole('radio', { name: /^Resume/ })).toBeVisible()
  await expect(page.getByRole('radio', { name: /^Discard/ })).toBeVisible()
})

test('a decision on a card that moved on shows the stale sentence', async ({ page, browser }) => {
  const path = await enterOpen(page, 'Result decided twice')
  await page.route('**/api/changes*', (route) => route.abort())
  const other = await browser.newPage()
  await signIn(other)
  await other.goto(path)
  await decided(other, 'Accepted')
  await answer(page).click()
  await expect(page.getByText(STALE)).toBeVisible({ timeout: 20_000 })
  await other.close()
})

test('the stages are addressable, the waiting one is tagged and the proof of a criterion opens from its row', async ({
  page,
}) => {
  const path = await enter(page, 'Result to read')
  const stages = page.getByRole('navigation', { name: 'Ticket stages' })
  await expect(stages.getByRole('link', { name: /\bVerify\b/ })).toHaveAttribute('aria-current', 'page')
  await expect(stages.getByRole('link', { name: /Verify.*Waits on you/ })).toBeVisible()
  await expect(page.getByRole('navigation', { name: 'Ticket tabs' })).toHaveCount(0)
  await page.goto(`${path}?tab=now`)
  await expect(stages.getByRole('link', { name: /\bVerify\b/ })).toHaveAttribute('aria-current', 'page')
  await page.goto(`${path}?tab=brief`)
  await expect(page).toHaveURL(/\?stage=brief$/)
  await expect(stages.getByRole('link', { name: 'Brief' })).toHaveAttribute('aria-current', 'page')
  await expect(page.getByText('Exports over 50 MB finish instead of timing out.')).toBeVisible()
  await stages.getByRole('link', { name: /\bVerify\b/ }).click()
  await expect(page).toHaveURL(/\?stage=verify$/)
  await expect(page.getByRole('heading', { name: 'What changed' })).toBeVisible()
  await page.goto(`${path}?tab=activity`)
  await page.getByText(/^Ticket history/).click()
  await expect(page.getByText('A Brief was submitted')).toBeVisible()
  await page.goto(path)
  await page.getByRole('button', { name: /^C2 / }).click()
  await expect(page.getByRole('link', { name: /example\.com\/shots\/progress\.png/ })).toBeVisible()
})

test('the header links the issue on every tab and shows no state next to the title while a tab waits', async ({
  page,
}) => {
  const path = await enter(page, 'Result to read')
  for (const tab of ['brief', 'result', 'activity']) {
    await page.goto(`${path}?tab=${tab}`)
    const issue = page.getByRole('link', { name: /^Issue #\d+/ })
    await expect(issue).toHaveAttribute('target', '_blank')
    await expect(page.getByRole('link', { name: /^Pull request #\d+/ })).toHaveAttribute('target', '_blank')
  }
  await expect(page.getByRole('main').getByText('Result ready', { exact: true })).toHaveCount(0)
})

test('an Intake ticket shows the check and the question sent to the reporter', async ({ page }) => {
  await enter(page, 'Intake waiting for the reporter')
  await expect(page.getByRole('heading', { name: 'Intake check' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Question sent to the reporter, round 1 of 2' })).toBeVisible()
  await expect(page.getByText('Which report shows the wrong year?')).toBeVisible()
  await expect(page.getByText('Waiting for the reporter. Nothing to do.')).toBeVisible()
})

test('an adopted pull request waiting on its author says so and lists the other pull requests', async ({ page }) => {
  const path = await enter(page, 'Adopted pull request waiting on its author')
  await expect(page.getByText('Adopted pull request by dev-sam')).toBeVisible()
  await expect(page.getByText('Waiting on author', { exact: true }).first()).toBeVisible()
  const stages = page.getByRole('navigation', { name: 'Ticket stages' })
  await expect(stages).not.toContainText('Build')
  await expect(stages.locator('[data-current]')).toContainText('Verify')
  await page.goto(`${path}?tab=activity`)
  await expect(page.getByText('Waiting on the author of the pull request.')).toBeVisible()
  const others = page.locator('section').filter({ has: page.getByRole('heading', { name: 'Other pull requests' }) })
  await expect(others).toContainText('Another take on the fix')
  await expect(others).toContainText('dev-lee')
})

test('the Result of an adopted pull request says that accepting merges it', async ({ page }) => {
  await enter(page, 'Adopted pull request with a result')
  await expect(page.getByText('Adopted pull request by dev-sam')).toBeVisible()
  await expect(page.getByText('Accept the Result to merge the pull request and finish the ticket.')).toBeVisible()
  await expect(page.getByRole('radio', { name: /^Accept/ })).toBeVisible()
})

test('the run timeline lists the reported steps oldest first, with the run facts', async ({ page }) => {
  await enter(page, 'Build with reported steps')
  await page.goto(`${new URL(page.url()).pathname}?stage=build`)
  const steps = page.getByRole('region', { name: 'Run timeline' }).locator('[data-kind="note"]')
  await expect(steps).toHaveCount(4)
  await expect(steps.first()).toContainText('Started from record version 3.')
  await expect(steps.last()).toContainText('Plan step 3 of 4: screenshots of both report pages.')
  await expect(page.getByRole('heading', { name: 'Run facts' })).toBeVisible()
  await expect(page.getByText('Cost so far (Admin)')).toBeVisible()
})

test('the verify-rounds question shows what the verifier asks and what the builder did', async ({ page }) => {
  await enter(page, 'Review rounds used up')
  const main = page.getByRole('main')
  await expect(main.getByRole('heading', { name: 'Where they differ after 2 review rounds' })).toBeVisible()
  await expect(main.getByRole('heading', { name: 'Verifier: last open finding' })).toBeVisible()
  await expect(main.getByText('A failed chunk is never retried').first()).toBeVisible()
  await expect(main.getByRole('heading', { name: 'Builder: last handoff' })).toBeVisible()
  await expect(main.getByText('I kept the chunked export')).toContainText('…')
  await expect(main.getByText('END', { exact: true })).toHaveCount(0)
  await main.getByRole('link', { name: 'Read the full handoff' }).click()
  await expect(page).toHaveURL(/\?stage=build&handoff=1#handoff$/)
  await expect(page.getByText(/did not add the retry the verifier asks for\. END$/)).toBeVisible()
})

for (const size of [{ width: 390, height: 844 }, { width: 1280, height: 800 }]) {
  test(`the verify-rounds question never scrolls the page sideways at ${size.width} px`, async ({ page }) => {
    await page.setViewportSize(size)
    await enter(page, 'Review rounds used up')
    await expect(answer(page)).toBeVisible()
    const over = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)
    expect(over).toBeLessThanOrEqual(0)
  })
}

test('an agent question in Build can send the ticket back to Brief with a note', async ({ page }) => {
  const path = await enterOpen(page, 'Question to send back to Brief')
  await page.getByRole('radio', { name: 'Back to Brief' }).click()
  await expect(answer(page)).toBeDisabled()
  await page.getByLabel('Say what is wrong with the Brief').fill('Redo the Brief as a redesign with a mockup first.')
  await answer(page).click()
  await expect(async () => {
    await page.goto(path)
    const stages = page.getByRole('navigation', { name: 'Ticket stages' })
    await expect(stages.locator('[data-current]')).toContainText('Brief', { timeout: 2_000 })
  }).toPass({ timeout: 40_000 })
  const note = 'Sent back to Brief: Redo the Brief as a redesign with a mockup first.'
  await onActivity(page, path, note)
})

test('dropping from the header asks in a dialog and leaves the Inbox, and Restore brings it back', async ({
  page,
}) => {
  const path = await enterOpen(page, 'Brief to archive')
  const title = await page.getByRole('heading', { level: 1 }).innerText()
  const dialogs: string[] = []
  page.on('dialog', (dialog) => {
    dialogs.push(dialog.type())
    void dialog.dismiss()
  })
  await page.getByRole('button', { name: 'Drop ticket' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('The issue is closed as not planned')
  await dialog.getByRole('button', { name: 'Archive ticket' }).click()
  await expect(dialog).toHaveCount(0)
  await page.goto(`${path}?tab=activity`)
  await expect(page.getByText('Archived. The ticket is out of the lists')).toBeVisible()
  expect(dialogs).toEqual([])
  await page.goto('/inbox')
  await showInboxList(page)
  await expect(page.locator('[data-inbox-row]').filter({ hasText: title })).toHaveCount(0)
  await page.goto(`${path}?tab=activity`)
  await page.getByRole('button', { name: 'Restore' }).click()
  await expect(page.getByRole('button', { name: 'Restore' })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Drop ticket' })).toBeVisible()
  await page.goto('/inbox')
  await showInboxList(page)
  await expect(inboxRow(page, title)).toBeVisible()
})

test('a free answer and an empty change request use the note field', async ({ page }) => {
  const path = await enterOpen(page, 'Question to answer in own words')
  await page.getByRole('radio', { name: 'None of these, my answer:' }).click()
  await expect(answer(page)).toBeDisabled()
  await page.getByLabel('Write your answer').fill('Stream it to object storage in chunks.')
  await answer(page).click()
  const own = 'The owner answered in their own words: Stream it to object storage in chunks.'
  await expect(async () => {
    await page.goto(`${path}?tab=activity`)
    await page.getByText(/^Ticket history/).click()
    await expect(page.getByRole('main').getByText(own).first()).toBeVisible({ timeout: 2_000 })
  }).toPass({ timeout: 40_000 })
  await openTicket(page, /Brief to comment on \d/)
  await page.getByRole('radio', { name: /^Disk/ }).click()
  await answer(page).click()
  await page.getByRole('radio', { name: /^Send back/ }).click()
  await page.getByLabel('Say what should change').fill('')
  await expect(answer(page)).toBeDisabled()
  await page.getByLabel('Say what should change').fill('Name the migration step.')
  await answer(page).click()
  const receipt = page.getByRole('status').filter({ hasText: 'Changes requested' })
  await expect(receipt).toBeVisible()
  await expect(receipt).toHaveCount(0, { timeout: 20_000 })
  const note = 'The owner asked for changes to the Brief: Name the migration step.'
  await expect(async () => {
    await page.goto(`${new URL(page.url()).pathname}?tab=activity`)
    await page.getByText(/^Ticket history/).click()
    await expect(page.getByText(note).first()).toBeVisible({ timeout: 2_000 })
  }).toPass({ timeout: 40_000 })
})
