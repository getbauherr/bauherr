import type { Payload } from 'payload'
import { afterAll, beforeAll, expect, it } from 'bun:test'
import { createTestDb, type TestDb } from './helpers/test-db'

let payload: Payload
const o = { overrideAccess: true } as const

let testDb: TestDb
beforeAll(async () => {
  testDb = await createTestDb('writes_mockups')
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

const workspace = async (slug: string) =>
  Number((await payload.create({ collection: 'workspaces', data: { name: slug, slug }, ...o })).id)

const connection = (workspaceId: number, slug: string, config: Record<string, string> = {}) =>
  payload.create({
    collection: 'connections',
    data: { name: slug, kind: 'llm-provider', provider: 'anthropic', slug, workspace: workspaceId, config },
    ...o,
  })

it('writes visual mockups unless the Connection of the standard tier says no', async () => {
  const { writesMockups } = await import('../src/app/(app)/lib/mockup-setting')
  const plain = await workspace('mockups-plain')
  await connection(plain, 'anthropic')
  expect(await writesMockups(payload, plain)).toBe(true)

  const off = await workspace('mockups-off')
  await connection(off, 'anthropic', { writesMockups: '0' })
  expect(await writesMockups(payload, off)).toBe(false)

  const named = await workspace('mockups-named')
  await connection(named, 'first', { writesMockups: '0' })
  await connection(named, 'second', { writesMockups: '1' })
  const tiers = {
    cheap: 'first/claude-haiku-5-5',
    standard: 'second/claude-sonnet-5-5',
    strong: 'first/claude-opus-5-5',
  }
  await payload.update({ collection: 'workspaces', id: named, data: { modelByTier: tiers }, ...o })
  expect(await writesMockups(payload, named)).toBe(true)
})

it('keeps the setting when the Connection is saved again without it', async () => {
  const id = await workspace('mockups-kept')
  const created = await connection(id, 'anthropic', { writesMockups: '0' })
  const saved = await payload.update({ collection: 'connections', id: created.id, data: { name: 'renamed' }, ...o })
  expect(saved.config).toMatchObject({ writesMockups: '0' })
})
