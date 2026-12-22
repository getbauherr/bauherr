/// Records what the TypeScript answers for the inputs of the Rust tests: `bun generate.ts`
/// writes the other files of this directory. Needs zod 4.6.7 on the module path.
import { writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const core = join(here, '../../../../../apps/server/src/core')
const load = (path: string) => import(join(core, path))

const { clean, sentence, title, firstWords } = await load('releases/notes-text.ts')
const { areaOf } = await load('releases/notes-areas.ts')
const { bumpOf, nextVersion, validVersion } = await load('releases/version.ts')
const notes = await load('releases/notes.ts')
const { forgeText } = await load('releases/forge-text.ts')
const { compareVersions, highestVersionTag } = await load('insights/range.ts')
const { applyChange } = await load('retro/changes.ts')
const { parseReply, openingTurn } = await load('retro/prompt.ts')
const { sectionsOf, partsFor } = await load('memory-sections.ts')
const { questionOf, stepLabel } = await load('releases/run-steps.ts')

const write = (name: string, value: unknown) =>
  writeFileSync(join(here, `${name}.json`), `${JSON.stringify(value, null, 1)}\n`)

const texts = [
  '',
  '   ',
  'Hello world',
  '  - leading dash and   spaces ',
  '* star item',
  '• bullet text',
  '--- many dashes',
  'Contact jo@example.com, see https://x.test or @jo. Closes #9 now.',
  'See owner/repo#12 and #7 for <b>bold</b> details',
  'a/b/c#1 tail',
  'foo#12bar and x#3',
  'version#2/3 owner.name/re-po#44',
  'mail me: a@b, not a mail; a@b.c is one',
  '@@x@@ y@z.',
  'http://a.b ftp://no https:// nothing',
  'https://one.test/a?b=c, then http://two.test',
  '`code` and _under_score and [link](x) <tag',
  '<a href="x">link</a> text <',
  'First sentence. Second sentence here! Third?',
  'No end punctuation but several words that go on and on and on and on and on and on until over the limit of words',
  'Trailing comma, semicolon; colon:',
  'ends with period.',
  'ends with question? yes',
  'ß straße über',
  'émoji 🎉 test. more',
  'tab\tseparated\nlines here',
  '#12',
  'x@y.z',
  'Mail a@b.co.',
  'a@b.c. next',
  'a  b. c',
  ' 1. numbered. 2. second',
  'Done!! Really?! ok',
  '\u00a0nbsp\u00a0text\u00a0',
  'word.\u00a0Next after nbsp',
]
write(
  'text',
  texts.map((text) => ({
    text,
    clean: clean(text),
    sentence3: sentence(text, 3),
    sentence20: sentence(text, 20),
    title2: title(text, 2),
    title4: title(text, 4),
    firstWords3: firstWords(text, 3),
  })),
)

const areaInputs = [
  [],
  ['nothing here'],
  ['A Memory thing'],
  ['product page', 'release'],
  ['SIGN-IN broken'],
  ['model gateway'],
  ['the chat request'],
  ['plans and tickets'],
]
write('areas', areaInputs.map((input) => ({ input, area: areaOf(...input) })))

const bumps = [
  [],
  [{ bug: false, tags: ['visible'], breaking: false }],
  [{ bug: false, tags: ['visible'], breaking: false }, { bug: false, tags: ['internal'], breaking: true }],
  [{ bug: false, tags: ['visible'], breaking: false }, { bug: true, tags: ['internal'], breaking: false }],
  [{ bug: true, tags: ['visible'], breaking: false }, { bug: false, tags: ['internal'], breaking: false }],
  [{ bug: false, tags: ['behaviour'], breaking: false }],
]
write('bump', bumps.map((input) => ({ input, bump: bumpOf(input) })))
const existing = [
  [['v0.6.0'], 'minor', []],
  [['v0.6.0'], 'major', []],
  [['v1.4.2', 'v1.3.0'], 'major', []],
  [['v1.4.2', 'v1.3.0'], 'minor', []],
  [['v1.4.2', 'v1.3.0'], 'patch', []],
  [['0.6.0'], 'minor', []],
  [['v0.6.0', 'v0.7.0-rc.1'], 'minor', []],
  [['v0.6.0', '0.6.1'], 'patch', []],
  [['v0.6.0', 'v0.8.0-rc.1'], 'minor', []],
  [['v0.7.0-rc.1'], 'minor', []],
  [[], 'minor', []],
  [['v1.0.0', '1.0.0'], 'patch', []],
  [['1.0.0', 'v1.0.0'], 'patch', []],
  [['v1.2.3+build.5'], 'patch', []],
  [['v1.2.3'], 'minor', ['v1.3.0', '1.3.1', 'v1.3.2-rc.1', 'junk']],
  [['v2.0.0', 'v10.0.0', 'v9.9.9'], 'major', ['v11.0.0']],
  [['v01.02.03'], 'patch', []],
]
write('next_version', existing.map(([tags, bump, used]) => ({ tags, bump, used, next: nextVersion(tags, bump, used) })))
const valid = [
  ['v0.7.0', ['v0.6.0']],
  ['0.6.0', ['v0.6.0']],
  ['v0.7', ['v0.6.0']],
  ['v0.7.0-rc.1', ['v0.6.0']],
  ['v0.7.0+b', ['v0.6.0']],
  ['v0.6.0', ['0.6.0']],
  ['V0.7.0', []],
  ['', []],
]
write('valid_version', valid.map(([name, tags]) => ({ name, tags, valid: validVersion(name, tags) })))

const compare = [
  ['1.2.3', 'v1.2.3'],
  ['v1.0.0', 'v1.0.0-rc.1'],
  ['v1.0.0-rc.2', 'v1.0.0-rc.10'],
  ['v1.0.0-rc.1', 'v1.0.0-rc.1.1'],
  ['v1.0.0-alpha', 'v1.0.0-beta'],
  ['v1.0.0-1', 'v1.0.0-alpha'],
  ['v0.9.0', 'v0.10.0'],
  ['v1.2.3', 'nightly'],
  ['nightly', 'v1.2.3'],
  ['v1.0.0-rc..1', 'v1.0.0-rc.1'],
  ['v1.0.0+b', 'v1.0.0'],
]
write(
  'compare',
  compare.map(([a, b]) => {
    try {
      return { a, b, order: Math.sign(compareVersions(a, b)) }
    } catch (error) {
      return { a, b, error: (error as Error).message }
    }
  }),
)
const tagSets = [
  ['v0.9.0', 'v0.10.0', 'latest', 'v0.10.0-rc.1'],
  ['v1.0.0-rc.2', 'v1.0.0-rc.10', 'v0.9.9'],
  ['nightly'],
  [],
  ['v1.0.0', '1.0.0'],
  ['1.0.0', 'v1.0.0'],
]
write('highest', tagSets.map((tags) => ({ tags, highest: highestVersionTag(tags) })))

const bodies = [
  '',
  '## All stages\n- One.\n\n## Brief\n- A visible change gets a mockup.\n\n## Build\n- Two.\n',
  '## Build\n- B.\n',
  '## Brief\n\n\n## Build\n- B.',
  '## Brief\n- a\n\n\n\n## Build\n- B.\n\n',
  'no heading\n- loose\n',
  '  ## Build  \n- x\n',
  '## Build\n',
  '\n\n',
  '## Build\n- x\n## Verify\n- y\n',
]
const changes = [
  { section: 'Brief', remove: '- A visible change gets a mockup.', add: '- New.' },
  { section: 'Brief', remove: null, add: '- Added.' },
  { section: 'Verify', remove: null, add: '- V.' },
  { section: 'Build', remove: 'gone', add: '- B.' },
  { section: 'Build', remove: '  - x ', add: 'multi\nline' },
  { section: 'All stages', remove: null, add: '- first' },
  { section: 'Review', remove: '', add: '- empty remove' },
]
write(
  'apply_change',
  bodies.flatMap((body) => changes.map((change) => ({ body, change, result: applyChange(body, change) }))),
)

const sectionBodies = [
  '## All stages\n- a\n\n## Brief\nbrief text\n\n## Other\nskip\n## Build\nbuild\n',
  '## Brief  \nx\n## Brief\ny\n',
  '##  Brief\nz\n## \nnone\n## Review\nr',
  '## Brief\r\nwin\r\n## Build\r\nb\r\n',
  'preface\n## Verify\nv',
  '',
  '## All stages\n## Build\t\n## Review\n## Review\n## \r\n\n',
]
write(
  'sections',
  sectionBodies.map((body) => ({
    body,
    sections: sectionsOf(body),
    parts: Object.fromEntries(['brief', 'build', 'review', 'verify'].map((stage) => [stage, partsFor(body, stage)])),
  })),
)

const proposal = '{"id":"p","level":"product","title":"t","change":{"section":"Build","add":"- x"}}'
const replies = [
  `Here you go: {"message":"Hi","proposals":[${proposal}]} done`,
  'no json here',
  '{"message":"m","proposals":[{"id":"p","level":"product","title":"t"}]}',
  '{"message":"  trimmed  ","agreed":[" a ","b"]}',
  '{"message":"   "}',
  '{"message":"m","proposals":[{"id":"t","level":"ticket","title":"T","ticket":{"title":"a","body":"b","repo":"factory"}}]}',
  '{"message":"m","proposals":[{"id":"t","level":"ticket","title":"T","change":{"section":"Build","add":"x"}}]}',
  '{"message":"m","proposals":[{"id":"p","level":"factory","title":"t","evidence":[1,2.0],"confidence":"high","cause":"c","change":{"section":"Review","remove":null,"add":"- y"}}]}',
  '{"message":"m","proposals":[{"id":"p","level":"factory","title":"t","evidence":[1.5],"change":{"section":"Review","add":"- y"}}]}',
  '{"message":"m","proposals":[{"id":"p","level":"nope","title":"t","change":{"section":"Review","add":"- y"}}]}',
  '{"message":"m","proposals":[{"id":"p","level":"product","title":"t","change":{"section":"Other","add":"- y"}}]}',
  '{"message":"m","proposals":[{"id":"p","level":"product","title":"t","change":null}]}',
  '{"message":"m","extra":1,"proposals":[]}',
  '[1,2]',
  '} {',
  '{"message":"a"} and {"message":"b"}',
  '{broken',
]
write(
  'reply',
  replies.map((raw) => {
    try {
      return { raw, reply: parseReply(raw) }
    } catch (error) {
      return { raw, error: (error as Error).message }
    }
  }),
)

const context = {
  label: 'Release 1',
  opening: {
    counts: { accepted: 2, runs: 5, questions: 1 },
    figures: [{ key: 'costUsd', value: 1.5, previous: null, history: [null, 2, 1.5], farOff: false }],
    tickets: [{ recordId: 7, title: 'Slow', verifyRounds: 6, sendBacks: 0, failedRuns: 0, questions: 0, off: ['Many verify rounds'] }],
  },
  notes: [{ recordId: 7, type: 'owner.note', note: 'hello' }],
  documents: { factory: 'F', workspace: '', product: 'P' },
  files: { 'AGENTS.md': 'a', 'CLAUDE.md': 'c' },
}
write('opening_turn', [{ context, turn: openingTurn(context) }])

const fact = (number: number, extra = {}) => ({
  number,
  title: `Show the report ${number} to people`,
  visible: true,
  bug: false,
  goal: '',
  changes: [`People see report ${number} in the list.`],
  areas: [],
  names: [],
  ...extra,
})
let counter = 0
const seeded = <T,>(run: () => T): T => {
  const originalUUID = crypto.randomUUID
  counter = 0
  crypto.randomUUID = () => `id-${counter++}` as never
  try {
    return run()
  } finally {
    crypto.randomUUID = originalUUID
  }
}

const ticketSets: Record<string, unknown[]> = {
  mixed: [fact(1), fact(2, { visible: false }), fact(3, { visible: false }), fact(4)],
  internal: [fact(5, { visible: false }), fact(6, { visible: false })],
  followUp: [
    fact(1, { title: 'Memory as documents' }),
    fact(2, { bug: true, names: [1], changes: ['The documents save again.'] }),
    fact(3, { bug: true, changes: ['Exports work again.'] }),
  ],
  dirty: [
    fact(1, { changes: ['Contact jo@example.com, see https://x.test or @jo. Closes #9 now.'] }),
    ...Array.from({ length: 7 }, (_, i) => fact(i + 2)),
    ...Array.from({ length: 4 }, (_, i) => fact(i + 30, { bug: true })),
  ],
  titles: [fact(12, { title: '#12', changes: [], goal: '' })],
  areas: [
    fact(1, { areas: ['release pipeline'], title: 'x' }),
    fact(2, { title: 'Sign-in works', changes: [], goal: 'Reset the account' }),
    fact(3, { title: 'Odd', changes: [], goal: '' }),
    fact(4, { bug: true, title: 'Bug without text', changes: [], goal: '' }),
  ],
  pair: [fact(1), fact(2, { bug: true })],
}
const answers: Record<string, unknown[]> = {
  mixed: [
    JSON.stringify({ items: [{ kind: 'new', area: 'Tickets', title: 'Show reports to all', text: 'Reports show up for everyone. Second.', tickets: [1, 4] }] }),
    '```json\n{"items":[{"kind":"new","text":"Fenced.","tickets":["4"],"title":null}]}\n```',
    '```\n{"items":[]}\n```',
    'not json',
    '{"items":"no"}',
    '[]',
    JSON.stringify({ items: [{ kind: 'new', text: '', tickets: [999] }] }),
  ],
  followUp: [
    JSON.stringify({
      items: [
        { kind: 'new', area: 'Memory', title: 'Memory as documents', text: 'You keep memory in documents.', tickets: [1] },
        { kind: 'fixed', area: 'Memory', title: null, text: 'The documents save again.', tickets: [2] },
        { kind: 'fixed', area: 'Factory', title: null, text: 'Exports work again.', tickets: [3] },
      ],
    }),
  ],
  pair: [
    JSON.stringify({
      items: [
        { kind: 'fixed', area: 'Tickets', title: null, text: 'Reports show.', tickets: [1] },
        { kind: 'new', area: 'Tickets', title: 'Bug gone now', text: 'It works.', tickets: [2] },
      ],
    }),
    JSON.stringify({ items: [{ kind: 'new', area: 'Tickets', title: 'Reports and fix', text: 'Both.', tickets: [1, 2] }] }),
    JSON.stringify({ items: [{ kind: 'new', area: 'Nonsense', title: 'One', text: 'Bad title and area.', tickets: [1, 1, 'x'] }] }),
    JSON.stringify({ items: [{ kind: 'old', text: 'bad kind', tickets: [1] }] }),
    JSON.stringify({ items: [{ kind: 'new', text: 'coerced', tickets: [true, '1', null] }] }),
    JSON.stringify({ items: [{ kind: 'new', title: 'Two words', text: ' - ok', tickets: ['0x2', [3], [], ['0b11'], [[1]]] }] }),
    JSON.stringify({ items: [{ kind: 'new', title: 'Two words', text: ' - ok', tickets: [[true]] }] }),
  ],
  dirty: [
    JSON.stringify({
      items: [
        ...Array.from({ length: 8 }, (_, i) => ({
          kind: 'new',
          area: i % 2 ? 'Nonsense' : undefined,
          title: i === 0 ? 'One' : 'A very long title with far too many words',
          text: Array.from({ length: 40 }, (_, j) => `word${j}`).join(' '),
          tickets: [i + 1],
        })),
        ...Array.from({ length: 4 }, (_, i) => ({ kind: 'fixed', area: 'Tickets', title: 'ignored', text: 'Fix it now.', tickets: [i + 30] })),
      ],
    }),
  ],
}
const strip = (items: { id: string }[]) => items.map(({ id: _id, ...rest }) => rest)
const out: unknown[] = []
for (const [name, tickets] of Object.entries(ticketSets)) {
  const classified = notes.classify(tickets)
  const plainItems = seeded(() => notes.plainNotes(classified))
  const entry: Record<string, unknown> = {
    name,
    tickets,
    listed: classified.listed.map((c: { number: number; area: string; followUps: number[]; followUpChanges: string[] }) => ({
      number: c.number,
      area: c.area,
      followUps: c.followUps,
      followUpChanges: c.followUpChanges,
    })),
    internal: classified.internal,
    plain: strip(plainItems),
    prompt: classified.listed.length === 0 ? null : notes.notesPrompt(classified),
    answers: (answers[name] ?? []).map((raw) => {
      const items = seeded(() => notes.limitNotes(raw as string, classified))
      return { raw, items: items === null ? null : strip(items) }
    }),
  }
  out.push(entry)
}
write('notes', out)

const item = (extra = {}) => ({
  id: 'x',
  kind: 'new',
  area: 'Memory',
  title: 'Memory as documents',
  text: 'You keep what the factory remembers in three documents.',
  tickets: [1],
  edited: false,
  added: false,
  removed: false,
  ...extra,
})
const forge = [
  { items: [item(), item({ id: 'y', kind: 'fixed', area: 'Factory', title: null, text: 'Tickets with a conflict no longer wait.' }), item({ id: 'z', title: 'Gone', removed: true })], internal: 3 },
  { items: [], internal: 2 },
  { items: [], internal: 1 },
  { items: [], internal: 0 },
  { items: [item({ kind: 'fixed', title: null, area: 'Settings' })], internal: 0 },
  { items: [item({ removed: true })], internal: 4 },
]
write(
  'forge_text',
  forge.map(({ items, internal }) => ({ items, internal, link: 'https://bauherr.example/releases?product=1', text: forgeText(items, internal, 'https://bauherr.example/releases?product=1') })),
)

const merge = [
  {
    existing: [item({ id: 'e', tickets: [5], edited: true }), item({ id: 'a', tickets: [5], added: true })],
    fresh: [item({ id: 'f', tickets: [9] })],
    release: [9],
  },
  { existing: [item({ id: 'a', tickets: [5], added: true })], fresh: [], release: [5] },
  { existing: [item({ id: 'e', tickets: [5], edited: true })], fresh: [], release: [5, 9] },
  {
    existing: [item({ id: 'e', tickets: [1], edited: true }), item({ id: 'r', tickets: [2], removed: true }), item({ id: 'u', tickets: [3] })],
    fresh: [item({ id: 'f1', tickets: [1] }), item({ id: 'f2', tickets: [2] }), item({ id: 'f3', tickets: [3] }), item({ id: 'f4', tickets: [4] })],
    release: [1, 2, 3, 4],
  },
  {
    existing: Array.from({ length: 5 }, (_, i) => item({ id: `k${i}`, tickets: [i + 1], edited: true })),
    fresh: [item({ id: 'n1', tickets: [6] }), item({ id: 'x1', kind: 'fixed', title: null, tickets: [7] })],
    release: [1, 2, 3, 4, 5, 6, 7],
  },
]
write('merge', merge.map((input) => ({ ...input, merged: notes.mergeNotes(input.existing, input.fresh, input.release) })))

const run = (state: string, failure: string | null, published: boolean) => ({
  id: 1,
  workspace: 1,
  product: 1,
  version: 'v1.0.0',
  sha: '0123456789abcdef',
  state,
  steps: [{ id: 'publish', status: published ? 'done' : 'todo', link: null, detail: null, at: null }],
  body: '',
  tickets: [],
  forgeRelease: null,
  failure,
})
write('questions', [
  run('running', null, false),
  run('failed', null, false),
  run('failed', 'The production deploy failed.', false),
  run('failed', 'x', true),
].map((r) => ({ run: r, question: questionOf(r) })))
write('labels', ['tag', 'deploy', 'wait', 'check', 'publish', 'tell'].map((id) => ({ id, label: stepLabel(id, { version: 'v1.0.0', sha: '0123456789abcdef' }) })))
