import { expect, test, type APIRequestContext, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { email } from './user'
import { ticketHref } from './inbox'

const password = () => readFileSync(process.env.E2E_PASSWORD_FILE!, 'utf8').trim()

const BUILDING = 'Stage view of a build'
const STOPPABLE = 'Stage view of a run to stop'
const BRIEF_WAITS = 'Stage view of a Brief that waits'
const DONE = 'Stage view of a finished ticket'

const signIn = async (page: Page) => {
  const url = process.env.BASE_URL ?? 'http://localhost:3000'
  await page.context().addCookies([{ name: 'bauherr-ws', value: 'stages', url }])
  await page.goto('/login')
  await page.getByLabel('Email').fill(email)
  await page.getByLabel('Password').fill(password())
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('banner')).toBeVisible()
}

const open = async (page: Page, title: string) => {
  const path = await ticketHref(page, title)
  await page.goto(path)
  await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
  return path
}

const stepper = (page: Page) => page.getByRole('navigation', { name: 'Ticket stages' })

test('a Brief that waits opens on Brief, and a later stage is not a link', async ({ page }) => {
  await signIn(page)
  await open(page, BRIEF_WAITS)
  await expect(stepper(page).getByRole('link', { name: 'Brief Waits on you' })).toHaveAttribute('aria-current', 'page')
  await expect(stepper(page).getByRole('link', { name: /\bBuild\b/ })).toHaveCount(0)
  await expect(page.getByRole('navigation', { name: 'Ticket tabs' })).toHaveCount(0)
})

test('a build opens on Build, the stepper moves between stages and old tab links redirect', async ({ page }) => {
  await signIn(page)
  const path = await open(page, BUILDING)
  await expect(stepper(page).getByRole('link', { name: /\bBuild\b/ })).toHaveAttribute('aria-current', 'page')
  await expect(page.getByRole('region', { name: 'Run timeline' })).toBeVisible()
  await expect(page.getByText('Plan · 0 of 3')).toBeVisible()
  await expect(page.getByText('Keep node --test for packages/runner.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Back to Brief' })).toBeVisible()
  await expect(page.getByText('The Builder is working on it.')).toHaveCount(0)
  await expect(page.getByText(/^Ticket history \(\d+ events\)$/)).toBeVisible()
  await expect(page.getByRole('region', { name: 'Relations' })).toBeVisible()
  await stepper(page).getByRole('link', { name: /\bBrief\b/ }).click()
  await expect(page).toHaveURL(/\?stage=brief$/)
  await expect(page.getByRole('heading', { name: 'Goal', exact: true })).toBeVisible()
  await page.goto(`${path}?tab=result`)
  await expect(page).toHaveURL(/\?stage=verify$/)
  await page.goto(`${path}?tab=activity`)
  await expect(page).toHaveURL(new RegExp(`${path}$`))
  await page.goto(`${path}?tab=brief`)
  await expect(page).toHaveURL(/\?stage=brief$/)
})

test('a finished ticket opens on Ship', async ({ page }) => {
  await signIn(page)
  await page.goto('/')
  await page.getByRole('region', { name: 'Factory board' }).getByRole('button', { name: /^Done/ }).click()
  await page.getByRole('link', { name: DONE }).first().click()
  await expect(page.getByRole('heading', { level: 1, name: DONE })).toBeVisible()
  await expect(stepper(page).getByRole('link', { name: /\bShip\b/ })).toHaveAttribute('aria-current', 'page')
  await expect(page.getByRole('heading', { name: 'Merge and deploy' })).toBeVisible()
})

test('Stop run releases the run, keeps the stage and offers Retry', async ({ page }) => {
  await signIn(page)
  await open(page, STOPPABLE)
  await page.getByRole('button', { name: 'Stop run' }).click()
  await expect(page.getByRole('button', { name: 'Stop run' })).toHaveCount(0)
  await expect(stepper(page).getByRole('link', { name: /\bVerify\b/ })).toBeVisible()
  const retry = page.getByRole('radio', { name: /^Retry/ })
  await expect(retry).toBeVisible()
  await expect(page.getByRole('radio', { name: 'Back to Brief' })).toBeVisible()
  await retry.click()
  await page.getByRole('button', { name: 'Answer', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Stop run' })).toBeVisible({ timeout: 30_000 })
})

type Answer = {
  status?: string
  runId: number
  leaseToken: string
  session: string
  referenceData: { newComments: { text: string }[] }
}

const tool = async (request: APIRequestContext, key: string, name: string, args: object) => {
  const reply = await request.post('/mcp', {
    headers: { authorization: `Bearer ${key}`, accept: 'application/json, text/event-stream' },
    data: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } },
  })
  expect(reply.ok()).toBe(true)
  const body = (await reply.json()) as { result: { content: { text: string }[]; isError?: boolean } }
  expect(body.result.isError ?? false, body.result.content[0]?.text).toBe(false)
  return JSON.parse(body.result.content[0]!.text) as Answer
}

const agentKey = async (page: Page): Promise<string> => {
  await page.goto('/settings/api-key')
  const connect = page.getByRole('region', { name: 'Connect a Claude Code session' })
  await page.getByLabel('Label').fill(`stages ${Date.now()}`)
  await page.getByRole('button', { name: 'Create agent key' }).click()
  await expect(connect).not.toContainText('<agent key>')
  const command = await connect.getByRole('status').first().textContent()
  const key = /Bearer (bha_\w+)"/.exec(command ?? '')?.[1]
  expect(key).toBeTruthy()
  return key!
}

test('typed steps, plan, criteria and steering follow the running agent @fake-forge', async ({
  page,
  request,
}, testInfo) => {
  await page.setViewportSize({ width: 1440, height: 1000 })
  await signIn(page)
  const key = await agentKey(page)
  const connect = { role: 'builder', label: 'stages', clientSession: 'stages-1', model: 'claude-sonnet-5' }
  const { session } = await tool(request, key, 'connect', connect)
  const work = await tool(request, key, 'next_work', { session })
  expect(work.status).toBe('work')
  const ids = { runId: work.runId, leaseToken: work.leaseToken }
  const output = '$ bun test\n 10 pass\n 0 fail\nRan 10 tests'
  const step = { text: 'bun test', kind: 'command', planStep: 2, output }
  await tool(request, key, 'heartbeat', { ...ids, step, criteria: [{ id: 'c1', status: 'met' }] })
  await tool(request, key, 'heartbeat', {
    ...ids,
    step: { text: 'Streaming the export', kind: 'edit', planStep: 2, files: ['export.ts'] },
  })
  const path = await open(page, BUILDING)
  const timeline = page.getByRole('region', { name: 'Run timeline' })
  const row = timeline.locator('[data-kind="command"]')
  await expect(row).toContainText('Ran bun test')
  await row.getByText('Show output').click()
  await expect(row).toContainText('Ran 10 tests')
  await expect(timeline.locator('[data-kind="edit"]')).toContainText('export.ts')
  await expect(page.getByText('Plan · 1 of 3')).toBeVisible()
  const criteria = page.getByRole('region', { name: 'Criteria and constraints' })
  await expect(criteria.locator('[data-state="done"]')).toHaveCount(1)
  await expect(page.getByText('Ticked by the builder from its own checks. The verifier confirms later.')).toBeVisible()
  const meta = /^builder · claude-sonnet-5 · started \d\d:\d\d · last sign of life \d+ (s|min) ago$/
  await expect(page.getByText(meta)).toBeVisible()
  await page.screenshot({ path: testInfo.outputPath('build-live-1440.png'), fullPage: true })

  const steer = `Keep node --test ${Date.now()}`
  await page.getByLabel('Steer this run. The message goes to the running agent.').fill(steer)
  await page.getByRole('button', { name: 'Send' }).click()
  const sent = timeline.locator('[data-kind="steer"]').filter({ hasText: steer })
  await expect(sent).toContainText('sent, not read yet')
  const answer = await tool(request, key, 'heartbeat', { ...ids, step: 'Read the steering message' })
  expect(answer.referenceData.newComments.map((c) => c.text)).toEqual([steer])
  await page.goto(path)
  await expect(sent).toContainText(/read by the builder \d\d:\d\d/)
})
