import type { Strip as Drawn } from '../generated/Strip'
import { figure, useSize } from '../size'

const WIDTH = 1248
const LEFT = 104
const ROOM = WIDTH - LEFT - 58
const TOP = 26
const HIGH = 58
const FOOT = TOP + HIGH

/** The first and the last moment in view, and the first one's time. */
export type View = { from: number; to: number; time: string }

type Props = { of: Drawn; view: View | null; isLive: boolean; open: (at: number) => void }

/** What the operator wrote and the context, reply by reply, with the place in view; a click goes there. */
export function Strip({ of, view, isLive, open }: Props) {
  const { size } = useSize()
  const wide = ROOM / of.bars.length
  const x = (place: number) => LEFT + place * wide
  const most = Math.max(...of.bars.map((bar) => bar.context), 1)
  return (
    <section className="t-strip">
      <svg viewBox={`0 0 ${WIDTH} ${FOOT + 30}`} role="img" aria-label="The session reply by reply: what you wrote and the context, with the place in view">
        <text x="0" y="13" className="t-name">
          You wrote
        </text>
        <text x="0" y="50" className="t-name">
          Context
        </text>
        {of.turns.map((turn, nth) => (
          <path key={nth} d={`M${x(turn.bar) + wide / 2} 3l4.5 8h-9Z`} fill="#fff">
            <title>{turn.time}</title>
          </path>
        ))}
        {of.bars.map((bar, place) => {
          const high = Math.max(((HIGH - 2) * bar.context) / most, 1)
          return (
            <g key={place} className="t-bar" onClick={() => open(bar.at)}>
              <title>{bar.said}</title>
              <rect x={x(place)} y={TOP} width={wide} height={HIGH} fill="transparent" />
              <rect x={x(place)} y={FOOT - high} width={Math.max(wide - 0.5, 1)} height={high} fill={bar.colour} />
            </g>
          )
        })}
        <path d={`M${LEFT} ${FOOT + 0.5}H${LEFT + ROOM}`} stroke="#2C459F" />
        <text x={LEFT + ROOM + 8} y={TOP + 11}>
          {figure(size, of.top).short}
        </text>
        {view && <Frame of={of} view={view} x={x} />}
        <text x={LEFT} y={FOOT + 22}>
          {of.from}
        </text>
        <text x={LEFT + ROOM} y={FOOT + 22} textAnchor="end">
          {of.to}
        </text>
        {isLive && (
          <>
            <circle className="s-pulse" cx={LEFT + ROOM + 2} cy={FOOT - 3} r="3.5" fill="#3DDC84" />
            <circle cx={LEFT + ROOM + 2} cy={FOOT - 3} r="3.5" fill="#3DDC84" />
          </>
        )}
      </svg>
    </section>
  )
}

/** The white frame around the replies in view, with the time of the first line. */
function Frame({ of, view, x }: { of: Drawn; view: View; x: (place: number) => number }) {
  const upTo = (at: number) => Math.max(of.bars.filter((bar) => bar.at <= at).length - 1, 0)
  let [from, to] = [x(upTo(view.from)) - 3, x(upTo(view.to) + 1) + 3]
  const middle = (from + to) / 2
  if (to - from < 12) [from, to] = [middle - 6, middle + 6]
  // Beside the times of the two ends its own would stand on them.
  const isClear = middle > LEFT + 110 && middle < LEFT + ROOM - 60
  return (
    <g pointerEvents="none">
      <rect x={from} y="0.75" width={to - from} height={FOOT + 4} rx="5" fill="#fff" fillOpacity=".14" stroke="#fff" strokeWidth="1.5" />
      {isClear && (
        <text x={middle} y={FOOT + 22} textAnchor="middle" className="t-name">
          {view.time}
        </text>
      )}
    </g>
  )
}
