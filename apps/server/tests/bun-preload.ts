import { setDefaultTimeout } from 'bun:test'

process.env.PAYLOAD_SECRET ??= 'test-secret'
process.env.ENCRYPTION_KEY ??= 'test-key'

setDefaultTimeout(120_000)
