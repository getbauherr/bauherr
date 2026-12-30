import { act, cleanup, render } from '@testing-library/react'
import { createElement, useState } from 'react'
import { afterEach, describe, expect, it, spyOn } from 'bun:test'
import { InboxThread } from '@/components/inbox/InboxThread'
import { useOutbox } from '@/components/inbox/use-outbox'
import { assistantText, userText, type ThreadModel } from '@/lib/inbox-thread'
import { inRouter } from './helpers/router'
import { stubGlobal, unstubAllGlobals } from './helpers/stubs'

const thread: ThreadModel = {
  id: '7:brief',
  recordId: 7,
  number: 1053,
  title: 'Question to steer',
  messages: [assistantText('ask', 'Which storage?')],
  decision: null,
  brief: null,
  suggestions: [],
}

const landed: ThreadModel = {
  ...thread,
  messages: [...thread.messages, userText('steer-1', 'Why?'), assistantText('steer-2', 'Because.')],
}

type Seen = { busy: boolean; sent: number; messages: number }

const setup = (answer: object) => {
  stubGlobal('fetch', async () => Response.json(answer))
  const seen: Seen[] = []
  const probe = { send: (_text: string) => {}, show: (_thread: ThreadModel) => {} }
  function Probe() {
    const [shown, show] = useState(thread)
    const outbox = useOutbox(shown)
    seen.push({ busy: outbox.busy, sent: outbox.sent.length, messages: shown.messages.length })
    probe.send = outbox.send
    probe.show = show
    return null
  }
  render(inRouter(createElement(Probe)))
  return { seen, probe }
}

const settle = () => act(async () => new Promise<void>((done) => setTimeout(done, 0)))

afterEach(() => {
  cleanup()
  unstubAllGlobals()
})

describe('the outbox of the ticket chat', () => {
  it('stays busy after the factory answered, until the thread holds the turn', async () => {
    const { seen, probe } = setup({})
    act(() => probe.send('Why?'))
    await settle()
    expect(seen.at(-1)).toEqual({ busy: true, sent: 1, messages: 1 })
  })

  it('is free again once the thread holds the turn', async () => {
    const { seen, probe } = setup({})
    act(() => probe.send('Why?'))
    await settle()
    act(() => probe.show(landed))
    expect(seen.at(-1)).toEqual({ busy: false, sent: 0, messages: 3 })
  })

  it('is free again when the message was refused', async () => {
    const { seen, probe } = setup({ error: 'The model gateway is not set up' })
    act(() => probe.send('Why?'))
    await settle()
    expect(seen.at(-1)).toEqual({ busy: false, sent: 0, messages: 1 })
  })
})

const threadOf = (sending: boolean) =>
  createElement(InboxThread, {
    messages: landed.messages,
    suggestions: [],
    sending,
    placeholder: 'Tell the factory',
    threadList: { threadId: thread.id, threads: [{ status: 'regular', id: thread.id, title: thread.title }] },
    onSend: () => {},
    frame: (conversation) => conversation,
  })

describe('the thread of the ticket chat', () => {
  it('goes to the end of the thread when sending is over, however fast the answer came', () => {
    const scrolled = spyOn(HTMLElement.prototype, 'scrollTo')
    const view = render(threadOf(true))
    scrolled.mockClear()
    view.rerender(threadOf(false))
    const viewport = view.container.querySelector('[data-slot$=thread-viewport]')
    expect(scrolled.mock.contexts).toContain(viewport)
    expect<unknown>(scrolled.mock.calls.at(-1)?.[0]).toEqual({ top: viewport?.scrollHeight, behavior: 'auto' })
    scrolled.mockRestore()
  })
})
