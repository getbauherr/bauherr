import { mkdirSync, mkdtempSync, utimesSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { afterEach, describe, expect, it, mock, spyOn } from 'bun:test'
import { stubEnv, unstubAllEnvs } from './helpers/stubs'
import { appVersion } from '../src/app/(app)/lib/version'

afterEach(() => {
  unstubAllEnvs()
  mock.restore()
  delete require.cache[require.resolve('../src/app/(app)/lib/version')]
})

describe('version helpers', () => {
  it('shows the release version the image was built with', () => {
    stubEnv('BAUHERR_VERSION', '0.2.0')
    stubEnv('BAUHERR_REVISION', 'abcdef1234')
    expect(appVersion()).toBe('v0.2.0')
  })

  it('shows plain dev without a build version or revision', () => {
    stubEnv('BAUHERR_VERSION', '')
    stubEnv('BAUHERR_REVISION', '')
    expect(appVersion()).toBe('dev')
  })

  it('shows dev+<short sha> for a dev build with a revision', () => {
    stubEnv('BAUHERR_VERSION', 'dev')
    stubEnv('BAUHERR_REVISION', '6857912abc')
    expect(appVersion()).toBe('dev+6857912')
  })

  it('adds the build day to a release version', () => {
    stubEnv('BAUHERR_VERSION', '1.2.3')
    stubEnv('BAUHERR_BUILD_DATE', '2026-11-11T16:42:10Z')
    expect(appVersion()).toBe('v1.2.3 · 2026-11-11')
  })

  it('shows the build time in UTC and the short sha for a dev build', () => {
    stubEnv('BAUHERR_VERSION', 'dev')
    stubEnv('BAUHERR_REVISION', '5a1112f9999')
    stubEnv('BAUHERR_BUILD_DATE', '2026-11-11T16:42Z')
    expect(appVersion()).toBe('dev · 2026-11-11 16:42 UTC · 5a1112f')
    stubEnv('BAUHERR_REVISION', '')
    expect(appVersion()).toBe('dev · 2026-11-11 16:42 UTC')
  })

  it('ignores an unreadable build date', () => {
    stubEnv('BAUHERR_VERSION', 'dev')
    stubEnv('BAUHERR_REVISION', '6857912abc')
    stubEnv('BAUHERR_BUILD_DATE', 'yesterday')
    expect(appVersion()).toBe('dev+6857912')
  })

  describe('an image built without BAUHERR_BUILD_DATE', () => {
    const imageAt = async (nodeEnv: string) => {
      const dir = mkdtempSync(path.join(tmpdir(), 'bauherr-version-'))
      mkdirSync(path.join(dir, '.next'))
      const id = path.join(dir, '.next/BUILD_ID')
      writeFileSync(id, 'x')
      const t = new Date('2026-11-13T13:20:53Z')
      utimesSync(id, t, t)
      spyOn(process, 'cwd').mockReturnValue(dir)
      stubEnv('NODE_ENV', nodeEnv)
      stubEnv('BAUHERR_VERSION', 'dev')
      stubEnv('BAUHERR_REVISION', '19ece9b1234')
      stubEnv('BAUHERR_BUILD_DATE', '')
      return (await import('../src/app/(app)/lib/version')).appVersion()
    }

    it('shows the time next build ran, in UTC, with the short sha', async () => {
      expect(await imageAt('production')).toBe('dev · 2026-11-13 13:20 UTC · 19ece9b')
    })

    it('shows no time outside production', async () => {
      expect(await imageAt('test')).toBe('dev+19ece9b')
    })

    it('falls back to the sha when the build marker is missing', async () => {
      spyOn(process, 'cwd').mockReturnValue(mkdtempSync(path.join(tmpdir(), 'bauherr-version-')))
      stubEnv('NODE_ENV', 'production')
      stubEnv('BAUHERR_VERSION', 'dev')
      stubEnv('BAUHERR_REVISION', '19ece9b1234')
      stubEnv('BAUHERR_BUILD_DATE', '')
      expect((await import('../src/app/(app)/lib/version')).appVersion()).toBe('dev+19ece9b')
    })
  })
})
