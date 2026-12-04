import pg from 'pg'
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'bun:test'
import { pruneRequestLogs } from '../../src/lib/gateway-usage'
import { createTestDb, type TestDb } from '../helpers/test-db'

const DAY = 86_400_000
let gwDb: TestDb
let gw: pg.Client

beforeAll(async () => {
  gwDb = await createTestDb('core_prune_logs')
  process.env.GATEWAY_DATABASE_URL = gwDb.url
  gw = new pg.Client({ connectionString: gwDb.url })
  await gw.connect()
  await gw.query('CREATE TABLE request_logs (id serial PRIMARY KEY, started_at timestamptz NOT NULL)')
}, 120_000)
afterAll(async () => {
  await gw?.end()
  await gwDb?.drop()
})
beforeEach(async () => {
  await gw.query('DELETE FROM request_logs')
})

const logAgo = (days: number) =>
  gw.query('INSERT INTO request_logs (started_at) VALUES ($1)', [new Date(Date.now() - days * DAY)])

const ages = async (): Promise<number[]> => {
  const found = await gw.query<{ days: number }>(
    'SELECT round(extract(epoch FROM now() - started_at) / 86400)::int AS days FROM request_logs ORDER BY 1',
  )
  return found.rows.map((row) => row.days)
}

describe('pruning the request log', () => {
  it('deletes rows older than 180 days and keeps newer ones', async () => {
    await logAgo(179)
    await logAgo(181)
    expect(await pruneRequestLogs()).toBe(1)
    expect(await ages()).toEqual([179])
  })

  it('honours BAUHERR_REQUEST_LOG_RETENTION_DAYS', async () => {
    process.env.BAUHERR_REQUEST_LOG_RETENTION_DAYS = '10'
    try {
      await logAgo(9)
      await logAgo(11)
      expect(await pruneRequestLogs()).toBe(1)
      expect(await ages()).toEqual([9])
    } finally {
      delete process.env.BAUHERR_REQUEST_LOG_RETENTION_DAYS
    }
  })
})
