import { sql } from '@payloadcms/db-postgres'
import { afterAll, beforeAll, describe, expect, it } from 'bun:test'
import { openMcp, type Mcp } from './mcp-harness'

let m: Mcp
beforeAll(async () => {
  m = await openMcp('core_mcp_ask_options')
}, 120_000)
afterAll(async () => {
  await m?.e.drop()
})

const status = async (runId: number) =>
  (await m.e.db.payload.db.drizzle.execute(sql`SELECT "status" FROM "stage_runs" WHERE "id" = ${runId}`)).rows[0]
    ?.status

describe('ask options', () => {
  it.each([
    ['back to Brief', ['Send back to Brief: full redesign from a mockup', 'Keep the gaps Brief']],
    ['discard', ['Discard this ticket', 'Keep going']],
    ['close', ['Close the ticket as done', 'Keep going']],
    ['park', ['Park the ticket for later', 'Keep going']],
    ['close this ticket', ['Close this ticket as done', 'Keep going']],
    ['park the ticket', ['Parking the ticket until #555 lands', 'Keep going']],
    ['park with a label', ['Parked: wait for the owner', 'Keep going']],
    ['send it back', ['Send it back to Build', 'Keep going']],
  ])('refuses an option that promises to %s and keeps the run claimed', async (_name, options) => {
    await m.e.drain()
    const record = await m.begin()
    const run = await m.claimed(m.alpha)
    const ids = { runId: run.runId, leaseToken: run.leaseToken }
    await expect(m.call('ask', { ...ids, question: 'How?', options }, m.agent(m.alpha))).rejects.toThrow(
      new RegExp(`Option "${options[0]}".*Back to Brief is already on the card`),
    )
    expect(await status(run.runId)).toBe('claimed')
    expect((await m.e.view(record)).waitingOn).toBe('agents')
    await m.e.drain()
  })

  it.each([
    ['Wait for #842'],
    ['Waiting on ticket #842 to land first'],
    ['Hold until #12'],
    ['Wait for 842'],
    ['Wait for PR #842'],
    ['Wait for ticket 842'],
    ['Wait for pull request 842'],
    ['Start after #842 is merged'],
  ])(
    'refuses the option "%s" that offers waiting for another ticket',
    async (option) => {
      await m.e.drain()
      const record = await m.begin()
      const run = await m.claimed(m.alpha)
      const ids = { runId: run.runId, leaseToken: run.leaseToken }
      const options = [option, 'Keep going']
      await expect(m.call('ask', { ...ids, question: 'How?', options }, m.agent(m.alpha))).rejects.toThrow(
        /offers waiting for another ticket/,
      )
      expect(await status(run.runId)).toBe('claimed')
      expect((await m.e.view(record)).waitingOn).toBe('agents')
      await m.e.drain()
    },
  )

  it.each([
    ['Yes: waive c2, c6, c7 now'],
    ['Move c2, c6, c7 to a follow-up ticket and pass this one'],
    ['Done: I ticked c2, c6, c7 under Drop criteria'],
    ['Drop criterion c2'],
    ['Skip the remaining criteria'],
    ['Accept anyway'],
    ['Accept the patch as it is'],
  ])('refuses the option "%s" that promises a factory action and names the suggestion', async (option) => {
    await m.e.drain()
    const record = await m.begin()
    const run = await m.claimed(m.alpha)
    const ids = { runId: run.runId, leaseToken: run.leaseToken }
    await expect(
      m.call('ask', { ...ids, question: 'How?', options: [option, 'Keep going'] }, m.agent(m.alpha)),
    ).rejects.toThrow(/promises a factory action.*suggestion/)
    expect(await status(run.runId)).toBe('claimed')
    expect((await m.e.view(record)).waitingOn).toBe('agents')
    await m.e.drain()
  })

  it.each([
    ['accept-anyway', undefined, /only possible in Verify/],
    ['drop-criteria', ['c2'], /only possible in Verify/],
    ['back-to-brief', undefined, /not possible at this stage/],
    ['accept-anyway', ['c2'], /Only drop-criteria names criteria/],
  ])('refuses the suggestion %s before Verify', async (choice, criteria, message) => {
    await m.e.drain()
    await m.begin()
    const run = await m.claimed(m.alpha)
    const ids = { runId: run.runId, leaseToken: run.leaseToken }
    const suggestion = { choice, ...(criteria === undefined ? {} : { criteria }) }
    await expect(
      m.call('ask', { ...ids, question: 'How?', options: ['Yes', 'No'], suggestion }, m.agent(m.alpha)),
    ).rejects.toThrow(message)
    expect(await status(run.runId)).toBe('claimed')
    await m.e.drain()
  })

  it.each([
    [['Close this modal on save', 'Send the payload back to the caller', 'Send back 404 for an unknown session']],
    [['Parking is out of scope', 'Send it back to the client as JSON', 'Discard it and recompute from source']],
    [['Wait for the nightly job', 'Wait 5 seconds before the retry', 'Hold the lock on item 7']],
    [['Wait for 2 days', 'Pause for 10 minutes', 'Start after 5 minutes']],
    [['Hold until 2027', 'Build after 2 more rounds', 'Wait for the owner']],
    [['Wait for CI to finish', 'Keep going']],
  ])('accepts normal options %#', async (options) => {
    await m.e.drain()
    const record = await m.begin()
    const run = await m.claimed(m.alpha)
    const ids = { runId: run.runId, leaseToken: run.leaseToken }
    expect(await m.call('ask', { ...ids, question: 'Which?', options }, m.agent(m.alpha))).toEqual({ status: 'asked' })
    expect(await m.e.view(record)).toMatchObject({ card: { card: 'question', options } })
    await m.e.drain()
  })
})
