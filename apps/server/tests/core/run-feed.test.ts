import { describe, expect, it } from 'bun:test'
import { runFeed, feedOfStage } from '../../src/core/views/run-feed'
import type { EventView } from '../../src/core/views/activity'
import type { RunView } from '../../src/core/views/ticket-parts'

const run = (over: Partial<RunView>): RunView => ({
  id: 1,
  stage: 'build',
  role: 'builder',
  status: 'submitted',
  leasedBy: null,
  steps: [],
  error: null,
  costUsd: null,
  model: null,
  criteriaChecks: {},
  context: null,
  startedAt: '2026-12-03T10:00:00.000Z',
  finishedAt: '2026-12-03T10:30:00.000Z',
  beatAt: '2026-12-03T10:30:00.000Z',
  ...over,
})

const event = (type: EventView['type'], kind: EventView['kind'], label: string, enters: EventView['enters']) => ({
  id: 1,
  type,
  actor: 'owner' as const,
  at: '2026-12-03T10:00:00.000Z',
  label,
  kind,
  tone: 'neutral' as const,
  state: null,
  enters,
})

describe('run feed', () => {
  it('numbers rounds per stage and role and keeps steps of old and new format', () => {
    const feed = runFeed({
      runs: [
        run({ id: 1, steps: [{ at: '2026-12-03T10:01:00.000Z', text: 'legacy' }] }),
        run({
          id: 2,
          status: 'claimed',
          startedAt: '2026-12-03T11:00:00.000Z',
          finishedAt: null,
          steps: [
            { at: '2026-12-03T11:01:00.000Z', text: 'a', kind: 'read', files: ['x.ts'] },
            { at: '2026-12-03T11:02:00.000Z', text: 'b', kind: 'command', status: 'done' },
            { at: '2026-12-03T11:03:00.000Z', text: 'c', kind: 'test' },
          ],
        }),
      ],
      events: [],
      steering: [
        { id: 5, at: '2026-12-03T11:02:30.000Z', author: 'sam', role: 'bauherr', text: 'steer', readAt: null },
      ],
    })
    const [first, second] = feedOfStage(feed, 'build')
    expect(first).toMatchObject({ round: 1, steps: [{ kind: 'note', text: 'legacy', status: 'done' }] })
    expect(second).toMatchObject({ round: 2 })
    const kinds = second?.type === 'run' ? second.steps.map((s) => `${s.kind}:${s.status}`) : []
    expect(kinds).toEqual(['read:done', 'command:done', 'steer:done', 'test:running'])
  })

  it('puts an event in the stage it happened in', () => {
    const feed = runFeed({
      runs: [],
      steering: [],
      events: [
        event('brief.approved', 'owner', 'Approved', 'build'),
        event('request.commented', 'other', 'c', null),
      ],
    })
    expect(feed).toEqual([{ type: 'event', id: 1, stage: 'intake', at: '2026-12-03T10:00:00.000Z', text: 'Approved' }])
  })
})
