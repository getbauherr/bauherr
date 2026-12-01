import type { Payload } from 'payload'
import { afterAll, beforeAll, expect, it } from 'bun:test'
import { hasApiKey, revokeApiKey, rotateApiKey } from '../src/lib/api-key'
import { createTestDb, testDbName, type TestDb } from './helpers/test-db'

let payload: Payload
const o = { overrideAccess: true } as const

let testDb: TestDb
beforeAll(async () => {
  testDb = await createTestDb('api_key')
  process.env.DATABASE_URL = testDb.url
  process.env.PAYLOAD_SECRET ??= 'test-secret'
  process.env.ENCRYPTION_KEY ??= 'test-key'
  delete process.env.GATEWAY_ADMIN_URL
  const { getPayload } = await import('payload')
  payload = await getPayload({ config: (await import('../src/payload.config')).default })
})

afterAll(async () => {
  await payload?.destroy()
  await testDb?.drop(payload)
})

const authAs = async (key: string) =>
  (await payload.auth({ headers: new Headers({ authorization: `bauherren API-Key ${key}` }) })).user

it('rotating changes the stored key, touches only the own record, and revoking disables it', async () => {
  const [a, b] = await Promise.all(
    ['a', 'b'].map((n) =>
      payload.create({
        collection: 'bauherren',
        data: { email: `${n}@x.io`, password: 'pw-123456', role: 'bauherr' },
        ...o,
      }),
    ),
  )
  expect(await hasApiKey(payload, a.id)).toBe(false)

  const first = await rotateApiKey(payload, a)
  expect(await hasApiKey(payload, a.id)).toBe(true)
  expect((await authAs(first))?.email).toBe('a@x.io')

  const second = await rotateApiKey(payload, a)
  expect(second).not.toBe(first)
  expect(await authAs(first)).toBeNull()
  expect((await authAs(second))?.email).toBe('a@x.io')
  expect(await hasApiKey(payload, b.id)).toBe(false)

  await revokeApiKey(payload, a)
  expect(await hasApiKey(payload, a.id)).toBe(false)
  expect(await authAs(second)).toBeNull()
})

it('refuses a missing Bauherr', async () => {
  await Promise.resolve(
    expect(rotateApiKey(payload, {} as Parameters<typeof rotateApiKey>[1])).rejects.toThrow('signed-in Bauherr'),
  )
  await Promise.resolve(expect(revokeApiKey(payload, { id: '' })).rejects.toThrow('signed-in Bauherr'))
})

it('runs in a database of its own', async () => {
  const { rows } = await payload.db.pool.query<{ name: string }>('SELECT current_database() AS name')
  expect(rows[0].name).toBe(testDbName('api_key'))
})
