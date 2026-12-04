import { afterEach, expect, it } from 'bun:test'
import { stubEnv, unstubAllEnvs } from './helpers/stubs'
import { gatewayPublicUrl } from '../src/lib/gateway'

afterEach(() => unstubAllEnvs())

it('defaults to loopback port 4000, follows GATEWAY_PORT and lets GATEWAY_PUBLIC_URL win', () => {
  stubEnv('GATEWAY_PORT', '')
  stubEnv('GATEWAY_PUBLIC_URL', '')
  expect(gatewayPublicUrl()).toBe('http://127.0.0.1:4000')
  stubEnv('GATEWAY_PORT', '4010')
  expect(gatewayPublicUrl()).toBe('http://127.0.0.1:4010')
  stubEnv('GATEWAY_PUBLIC_URL', 'https://gw.example.com/')
  expect(gatewayPublicUrl()).toBe('https://gw.example.com')
})
