import type { ReleasesPageView } from '@/api/types/pages'
import { answerReleaseAction, releaseAction } from '@/api/actions/releases'
import { ReleaseControl } from './ReleaseControl'

type Props = ReleasesPageView & { refused: string | undefined }

export function ReleaseSection({ view, panel, refused }: Props) {
  const product = view.product?.id
  if (product === undefined || panel === null) return null
  const actions = { release: releaseAction, answer: answerReleaseAction }
  return <ReleaseControl panel={panel} product={product} refused={refused ?? null} actions={actions} />
}
