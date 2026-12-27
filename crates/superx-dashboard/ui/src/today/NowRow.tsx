import type { Box } from '../generated/Box'
import type { Running } from '../generated/Running'
import { AsTable } from '../parts/AsTable'
import { Lights } from './Lights'
import { Tile } from './Tile'

/** How many tiles stand in a row. */
const IN_A_ROW = 4

/** Running now: a tile for each session that runs or is paused, and the lights beside them. */
export function NowRow({ running, boxes }: { running: Running; boxes: Box[] }) {
  const { cards, none } = running
  const tiles = Math.max(cards.length, 1)
  // Up to three tiles share their row with the lights; from four on the
  // lights take what the last row of tiles leaves, or a row of their own.
  const columns = tiles < IN_A_ROW ? tiles + 1 : IN_A_ROW
  const places = tiles < IN_A_ROW ? 1 : IN_A_ROW - (tiles % IN_A_ROW)
  const first = cards[0]
  return (
    <>
      <div className="now" style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}>
        {cards.map((card) => (
          <Tile key={card.session} card={card} />
        ))}
        {cards.length === 0 && (
          <div className="session none" role="status">
            <svg className="sign" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
              <circle cx="8" cy="8" r="4.5" fill="none" stroke="#B9C8F7" strokeWidth="1.8" />
            </svg>
            <span>{none}</span>
          </div>
        )}
        <Lights boxes={boxes} places={places} />
      </div>
      {first && (
        <AsTable
          head={['Replies in the last two hours', ...cards.map((card) => [card.product, card.key].filter(Boolean).join(' '))]}
          rows={first.bars.map((bar, place) => [bar.when, ...cards.map((card) => card.bars[place]?.said ?? '')])}
        />
      )}
    </>
  )
}
