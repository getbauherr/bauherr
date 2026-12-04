import { describe, expect, it } from 'bun:test'
import { backFromOf, backMoveOf, progressOf, silentMinutesOf, type StageEvent } from '../../src/core/views/card-meta'

const at = (minute: number) => new Date(Date.UTC(2026, 0, 1, 12, minute))
const trail = (...types: string[]): StageEvent[] => types.map((type, index) => ({ type, at: at(index) }))

describe('progress of a running card', () => {
  it('is the latest plan step of the run over the steps of the Brief', () => {
    expect(progressOf(2, 5)).toEqual({ step: 2, of: 5 })
  })

  it('stays hidden when the step or the plan is unknown', () => {
    expect(progressOf(null, 5)).toBeNull()
    expect(progressOf(2, 0)).toBeNull()
  })

  it('never reads past the end of a plan that was shortened', () => {
    expect(progressOf(7, 4)).toEqual({ step: 4, of: 4 })
  })
})

describe('silence of a claimed run', () => {
  it('counts whole minutes once the run was silent for ten minutes', () => {
    expect(silentMinutesOf(12.5 * 60_000)).toBe(12)
    expect(silentMinutesOf(10 * 60_000)).toBe(10)
  })

  it('is absent for a fresh run and for a run without a lease', () => {
    expect(silentMinutesOf(9 * 60_000 + 59_000)).toBeNull()
    expect(silentMinutesOf(null)).toBeNull()
  })
})

describe('moving back', () => {
  it('names Verify when verify sent the ticket to Build', () => {
    const moves = trail('intake.accepted', 'brief.approved', 'build.submitted', 'verify.changes')
    expect(backMoveOf(moves, false)).toEqual({ from: 'verify', at: at(3), now: 'build' })
  })

  it('names Ship when the Result was sent back', () => {
    const moves = trail('brief.approved', 'build.submitted', 'verify.passed', 'result.sent-back')
    expect(backMoveOf(moves, false)).toMatchObject({ from: 'ship', now: 'build' })
  })

  it('names Build when an approved Brief goes back to the Brief', () => {
    const moves = trail('intake.accepted', 'brief.approved', 'brief.changes-requested')
    expect(backMoveOf(moves, false)).toMatchObject({ from: 'build', now: 'brief' })
  })

  it('ignores a change request that comes before the Brief was approved', () => {
    expect(backMoveOf(trail('intake.accepted', 'brief.changes-requested'), false)).toBeNull()
  })

  it('is gone once the ticket moved forward again', () => {
    const moves = trail('brief.approved', 'build.submitted', 'verify.changes', 'build.submitted')
    expect(backMoveOf(moves, false)).toBeNull()
  })

  it('does not move an adopted ticket for Verify rounds', () => {
    expect(backMoveOf(trail('brief.approved', 'verify.changes'), true)).toBeNull()
  })

  it('only counts when the ticket still sits where the move led', () => {
    const moves = trail('brief.approved', 'build.submitted', 'verify.changes')
    expect(backFromOf({ moves, adopted: null, stage: 'build' })).toEqual({ from: 'verify', at: at(2) })
    expect(backFromOf({ moves, adopted: null, stage: 'verify' })).toBeNull()
  })
})
