import type { Arena } from '../generated/Arena'
import type { Mark as Model } from '../generated/Mark'
import type { Tick } from '../generated/Tick'
import type { Size } from '../size'
import { Chart, type Mark } from './Chart'
import { names, type Spot } from './names'
import { around, circle } from './shapes'

const WIDTH = 1296
/** The ground the marks stand on. */
const [X0, X1, Y0, Y1] = [96, 1252, 24, 452]
/** The room over the first line of the scale up, and under its last, for the largest marks. */
const OVER = 56
const UNDER = 94
/** A mark is never smaller than this, and grows by this for the square root of its turns. */
const LEAST = 9
const GROWS = 1.7
/** The other size is drawn when it stands at least this far from the mark. */
const APART = 4
const DEEP = '#0A1A58'
const LINE = '#2C459F'
const LIVE = '#3DDC84'

type Placed = Model & { x: number; y: number; r: number; ghost: number | null; isOff: boolean }

/** Every model and effort: tokens written for a turn against how often it was stopped. */
export function ArenaChart({ arena, size, opens }: { arena: Arena; size: Size; opens: string | null }) {
  const placed = arena.marks.map((mark) => place(mark, arena, size))
  const spots = names(
    placed.map((mark) => ({ x: mark.x, y: mark.y, r: mark.r, name: label(mark) })),
    [X0, Y0, X1, Y1],
    [
      [X0, Y0, X0 + 200, Y0 + 34],
      [X1 - 210, Y1 - 32, X1, Y1],
    ],
  )
  const marks = placed.map(
    (mark): Mark => ({ d: '', hit: circle(mark.x, mark.y, mark.r + 6), fill: mark.colour, hover: mark.hover, x: mark.x, y: mark.y - mark.r }),
  )
  return (
    <Chart
      label="Every model and effort: tokens written for a turn against how often you stopped it; the size is your turns"
      width={WIDTH}
      height={Y1 + 52}
      marks={marks}
      minWidth={900}
      opens={opens}
    >
      <Ground arena={arena} />
      {placed.map((mark) => (
        <Drawn key={mark.name} mark={mark} />
      ))}
      {placed.map((mark) => mark.ghost !== null && <Other key={mark.name} mark={mark} at={mark.ghost} />)}
      {placed.map((mark, index) => (
        <Name key={mark.name} mark={mark} spot={spots[index]} />
      ))}
    </Chart>
  )
}

function label(mark: Model): string {
  return mark.name.replace(', ', ' · ')
}

/** Where a number stands across: on a scale of powers of ten from the first tick to the last. */
function across(n: number, ticks: Tick[]): number {
  const [first, last] = [ticks[0]?.n ?? 1, ticks.at(-1)?.n ?? 10]
  const share = (Math.log10(Math.min(Math.max(n, first), last)) - Math.log10(first)) / (Math.log10(last) - Math.log10(first) || 1)
  return X0 + share * (X1 - X0)
}

/** Where a number stands up: none at the top. */
function up(n: number, ticks: Tick[]): number {
  const most = ticks.at(-1)?.n || 1
  return Y0 + OVER + (Math.min(n, most) / most) * (Y1 - Y0 - OVER - UNDER)
}

/** A mark where the chosen size puts it, and where the other size would. */
function place(mark: Model, arena: Arena, size: Size): Placed {
  const counted = mark.tokens.n
  // What has no size has no place on the scale in one size.
  const one = mark.tokens.one && mark.tokens.one.n > 0 ? mark.tokens.one.n : null
  const isOff = size === 'one' && mark.tokens.one !== null && one === null
  const [here, there] = size === 'one' && one !== null ? [one, counted] : [counted, one]
  const x = across(here, arena.across)
  const ghost = there === null || mark.is_too_few ? null : across(there, arena.across)
  return {
    ...mark,
    x,
    y: up(mark.stops, arena.up),
    r: Math.max(LEAST, Math.sqrt(mark.turns) * GROWS),
    ghost: ghost !== null && Math.abs(ghost - x) >= APART ? ghost : null,
    isOff,
  }
}

/** The ground, the two scales and the two corners that have a name. */
function Ground({ arena }: { arena: Arena }) {
  return (
    <>
      <defs>
        <radialGradient id="arena-lean" cx="0" cy="0" r="1">
          <stop offset="0" stopColor="#8FB0FF" stopOpacity="0.42" />
          <stop offset="1" stopColor="#8FB0FF" stopOpacity="0" />
        </radialGradient>
      </defs>
      <rect x={X0} y={Y0} width={X1 - X0} height={Y1 - Y0} rx="10" fill={DEEP} fillOpacity="0.45" />
      <rect x={X0} y={Y0} width={(X1 - X0) * 0.62} height={(Y1 - Y0) * 0.8} rx="10" fill="url(#arena-lean)" />
      {arena.across.map((tick) => {
        const x = across(tick.n, arena.across)
        return (
          <g key={tick.said}>
            <path d={`M${x} ${Y0}V${Y1}`} stroke={LINE} strokeOpacity="0.5" />
            <text x={x} y={Y1 + 18} textAnchor="middle">
              {tick.said}
            </text>
          </g>
        )
      })}
      {arena.up.map((tick) => {
        const y = up(tick.n, arena.up)
        return (
          <g key={tick.said}>
            <path d={`M${X0} ${y}H${X1}`} stroke={LINE} strokeOpacity="0.5" />
            <text x={X0 - 10} y={y + 4} textAnchor="end">
              {tick.said}
            </text>
          </g>
        )
      })}
      <text x={(X0 + X1) / 2} y={Y1 + 40} textAnchor="middle" className="axis">
        Tokens written for a turn →
      </text>
      <text transform={`translate(34 ${(Y0 + Y1) / 2}) rotate(-90)`} textAnchor="middle" className="axis">
        ← You stopped it, for 100 turns
      </text>
      <text x={X0 + 16} y={Y0 + 24} className="corner">
        LEAN · RARELY STOPPED
      </text>
      <text x={X1 - 16} y={Y1 - 14} textAnchor="end" className="corner far">
        HUNGRY · OFTEN STOPPED
      </text>
    </>
  )
}

/** One model and effort: its mark, the share of thinking around it, and its pulse while a session runs on it. */
function Drawn({ mark }: { mark: Placed }) {
  const { x, y, r, colour } = mark
  const arc = around(r + 5)
  return (
    <g opacity={mark.isOff ? 0.4 : 1}>
      {mark.is_live && <circle className="pulse-ring" cx={x} cy={y} r={r} fill="none" stroke={LIVE} strokeWidth="3" />}
      {mark.is_too_few ? (
        <circle cx={x} cy={y} r={r} fill={colour} fillOpacity="0.12" stroke={colour} strokeWidth="1.8" strokeDasharray="3 3" />
      ) : (
        <circle cx={x} cy={y} r={r} fill={colour} fillOpacity="0.9" stroke={DEEP} strokeWidth="2" style={{ filter: `drop-shadow(0 0 12px ${colour})` }} />
      )}
      {!mark.is_too_few && mark.thinking !== null && mark.thinking > 0 && (
        <circle
          cx={x}
          cy={y}
          r={r + 5}
          fill="none"
          stroke="#fff"
          strokeWidth="2.6"
          strokeLinecap="round"
          strokeDasharray={`${Math.min(mark.thinking, 1) * arc} ${arc}`}
          transform={`rotate(-90 ${x} ${y})`}
        />
      )}
      {mark.is_live && <circle cx={x + r * 0.72} cy={y - r * 0.72} r="4.5" fill={LIVE} stroke="#fff" strokeWidth="1.5" />}
    </g>
  )
}

/** Where a mark stands across in the other of the two sizes: a hollow mark, joined to it. */
function Other({ mark, at }: { mark: Placed; at: number }) {
  return (
    <g>
      <path d={`M${mark.x} ${mark.y}H${at}`} stroke="#fff" strokeOpacity="0.6" strokeDasharray="2 3" />
      <circle cx={at} cy={mark.y} r="3.6" fill={DEEP} stroke="#fff" strokeWidth="1.6" />
    </g>
  )
}

function Name({ mark, spot }: { mark: Placed; spot: Spot | undefined }) {
  if (!spot) return null
  return (
    <g>
      {spot.line && <path d={`M${mark.x} ${mark.y}L${spot.line[0]} ${spot.line[1]}`} stroke="#fff" strokeOpacity="0.7" />}
      <text x={spot.x} y={spot.y} className={mark.is_too_few || mark.isOff ? 'mark-name few' : 'mark-name'} stroke={DEEP}>
        {label(mark)}
      </text>
    </g>
  )
}
