import { describe, expect, it } from 'bun:test'
import { questionFacts, type FactSource } from '../../src/app/(app)/lib/question-facts'
import { failureSummary, plainReason, type FailureView } from '../../src/core/views/failures'
import { contextOf, type ContextSource } from '../../src/core/steer/context'
import { emptyRecord } from '../../src/core/record/schema'
import { source } from '../helpers/ticket-source'

const DRAFT =
  'GitHub PUT /repos/o/r/pulls/7/merge -> 405: {"message":"Pull Request is still a draft",' +
  '"documentation_url":"https://docs.github.com/rest/pulls/pulls#merge-a-pull-request","status":"405"}'

const merge = (reason = DRAFT): FailureView => ({ stage: 'ship', runId: 'merge', reason })
const build = (reason: string): FailureView => ({ stage: 'build', runId: '12', reason })

const viewOf = (failures: FailureView[]): FactSource => ({
  failures,
  runs: [],
  events: [],
  facts: null,
  deploy: null,
})

describe('failure facts', () => {
  it('names a merge failure and the forge message without JSON or links', () => {
    expect(questionFacts(viewOf([merge(), merge()]), 'failed-runs')).toEqual([
      'The merge failed 2 times.',
      'GitHub said: "Pull Request is still a draft."',
    ])
  })

  it('counts agent runs and shows the last error', () => {
    expect(questionFacts(viewOf([build('timeout'), build('no output')]), 'failed-runs')).toEqual([
      '2 runs failed.',
      'Last error: no output.',
    ])
  })

  it('lists both when merge and runs failed', () => {
    const facts = questionFacts(viewOf([build('timeout'), merge()]), 'failed-runs')
    expect(facts).toEqual([
      'The merge failed 1 time.',
      'GitHub said: "Pull Request is still a draft."',
      '1 run failed.',
      'Last error: timeout.',
    ])
  })

  it('never says 0 runs failed', () => {
    expect(questionFacts(viewOf([]), 'failed-runs')).toEqual([])
  })

  it('words the question by what failed', () => {
    expect(failureSummary([merge(), merge()])).toBe(
      'The merge on GitHub failed twice in a row. What should the factory do?',
    )
    expect(failureSummary([build('x'), merge()])).toBeNull()
    expect(plainReason(build('boom at https://x.y/z'))).toBe('boom at.')
  })

  it('gives the steer turn the same reason', () => {
    const view: ContextSource = {
      number: 7,
      title: 't',
      stage: 'verify',
      waitingOn: 'owner',
      record: emptyRecord(source, 'change'),
      card: null,
      decision: null,
      events: [],
      failures: [merge()],
    }
    const { failures } = contextOf(view)
    expect(failures).toEqual([{ what: 'the merge', reason: 'GitHub said: "Pull Request is still a draft."' }])
  })
})
