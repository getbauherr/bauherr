import { type LiveVersion } from '../releases/live'
import type { TicketStatus } from './status'

export type StoryImage = { id: number; caption: string }

export type StoryFile = { name: string; url: string; image: boolean }

export type StoryList = { heading: string; items: string[] }

export type StoryKind = 'sent' | 'plan' | 'approved' | 'comment' | 'ready' | 'live' | 'closed'

export type StoryEvent = {
  id: string
  kind: StoryKind
  at: string
  who: string
  title: string
  text: string
  images: StoryImage[]
  files: StoryFile[]
  lists: StoryList[]
  seen: string | null
}

export type RequestStory = {
  recordId: number
  number: number
  title: string
  status: TicketStatus
  ended: 'accepted' | 'closed' | null
  live: LiveVersion | null
  events: StoryEvent[]
  about: { type: string; by: string; created: string; product: string }
  links: { issue: string | null; staging: string | null }
}
