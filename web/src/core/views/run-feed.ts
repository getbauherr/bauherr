import type { Stage } from '../events'
import type { RunView } from '@/api/types/views'
export type { FeedStep } from '@/api/generated/FeedStep'
import type { FeedItem } from '@/api/generated/FeedItem'

export type { FeedItem }

export type FeedRun = Extract<FeedItem, { type: 'run' }>

export type FeedEvent = Extract<FeedItem, { type: 'event' }>

const LIVE = ['queued', 'claimed']

export const isLive = (run: Pick<RunView, 'status'>): boolean => LIVE.includes(run.status)

export const feedOfStage = (feed: FeedItem[], stage: Stage): FeedItem[] => feed.filter((item) => item.stage === stage)
