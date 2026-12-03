import type { StageStat, Stats } from '../../../../core/views/stats'
import type { Board, BoardCard } from '../../../../core/views/board'
import { laneCursor } from '../../../../core/views/board'
import { blockingFirst, rolesOf, type BoardView } from '../../lib/board-relations'
import { LANE_PAGE, STAGE_NAMES, type Show } from '../../lib/factory'
import { BoardDndProvider } from './board-dnd'
import { EmptyChips } from './EmptyChips'
import { EmptyLane } from './EmptyLane'
import { countLabel, countOf } from './lane-count'
import { ParentBands } from './ParentBands'
import { RelationScope } from './RelationScope'
import { StageColumn } from './StageColumn'

const LANES = 'flex flex-col items-stretch gap-3 md:flex-row md:items-start'

const moreOf = (cards: BoardCard[], stat: StageStat, lanes: Board, view: BoardView, show: Show, product?: number) => {
  const last = cards.at(-1)
  if (stat.stage === 'done' || last === undefined) return undefined
  const total = lanes.totals?.[stat.stage] ?? stat.total
  return {
    stage: stat.stage,
    pageSize: LANE_PAGE,
    show,
    product,
    relation: view.relation,
    total,
    cursor: cards.length < total ? laneCursor(last) : null,
  }
}

type Props = {
  lanes: Board
  parents: Board | null
  stats: Stats
  show: Show
  view: BoardView
  product: number | undefined
}

const cardsOf = (board: Board): BoardCard[] => [...Object.values(board.stages).flat(), ...board.parked]

type Flat = Pick<Props, 'lanes' | 'stats' | 'show' | 'view' | 'product'>

function FlatLanes({ lanes, stats, show, view, product }: Flat) {
  const entries = stats.stages.map((stat) => {
    const cards = blockingFirst(lanes.stages[stat.stage])
    const held = stat.stage === 'intake' ? lanes.held : []
    const parked = stat.stage === 'brief' ? lanes.parked : []
    const total = lanes.totals?.[stat.stage] ?? stat.total
    const count = countOf({ stat, cards, held, parked, total })
    return { stat, cards, held, parked, total, count }
  })
  const empty = entries
    .filter((entry) => entry.count === 0)
    .map(({ stat, count }) => ({
      stage: stat.stage,
      name: STAGE_NAMES[stat.stage],
      count: countLabel(stat.stage, count),
    }))
  return (
    <BoardDndProvider>
      <EmptyChips chips={empty} />
      <div className={LANES}>
        {entries.map(({ stat, cards, held, parked, total, count }) =>
          count === 0 ? (
            <EmptyLane
              key={stat.stage}
              stage={stat.stage}
              name={STAGE_NAMES[stat.stage]}
              count={countLabel(stat.stage, count)}
            />
          ) : (
            <StageColumn
              key={stat.stage}
              stat={stat}
              cards={cards}
              show={show}
              count={total}
              more={moreOf(lanes.stages[stat.stage], stat, lanes, view, show, product)}
              held={held}
              parked={parked}
            />
          ),
        )}
      </div>
    </BoardDndProvider>
  )
}

export function FactoryBoard({ lanes, parents, stats, show, view, product }: Props) {
  const everyCard = parents ? [...cardsOf(parents), ...cardsOf(lanes)] : cardsOf(lanes)
  return (
    <RelationScope roles={rolesOf(everyCard)}>
      <div role="region" aria-label="Factory board" className="@container">
        {parents ? (
          <ParentBands
            parents={cardsOf(parents)}
            lanes={lanes}
            view={view}
            show={show}
            product={product}
          />
        ) : (
          <FlatLanes lanes={lanes} stats={stats} show={show} view={view} product={product} />
        )}
      </div>
    </RelationScope>
  )
}
