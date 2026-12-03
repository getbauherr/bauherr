import { expect, it, mock } from 'bun:test'
import { tierModels } from '../src/lib/gateway'
import { stubPayload } from './helpers/stub-payload'

it('reads Connections with a select, so old migrations stay independent of later columns', async () => {
  const find = mock().mockResolvedValue({ docs: [{ provider: 'anthropic', slug: 'a' }] })
  await tierModels(stubPayload({ find }), { id: 1, slug: 'w' })
  expect(find).toHaveBeenCalledWith(
    expect.objectContaining({ collection: 'connections', select: { provider: true, slug: true } }),
  )
})
