import type { DayClock } from '../generated/DayClock'
import type { ClockTicks } from '../generated/ClockTicks'
import { figure, type Size } from '../size'
import { Chart, type Mark } from './Chart'
import { circle, largest } from './shapes'

/** The drawing, its middle, where the bars begin, and how long the longest is. */
const SIDE = 540
const MIDDLE = SIDE / 2
const [INNER, LONG] = [112, 118]
const OUTER = INNER + LONG
/** The gap at each side of a bar. */
const GAP = 0.006
const HOURS = [0, 3, 6, 9, 12, 15, 18, 21]
/** From where to where a tick stands, inside the bars. */
const TURN: [number, number] = [INNER - 13, INNER - 5]
const STOP: [number, number] = [INNER - 19, INNER - 3]
/** How far from a tick, along the circle, the pointer still finds it. */
const NEAR = 0.02

type Props = { clock: DayClock; size: Size }

/**
 * A range around a clock of 24 hours: tokens written in each quarter hour by
 * model, the usual day, the operator's turns and stops, and now. Of a longer
 * range the days lie one on the other, and the usual day as often.
 */
export function ClockChart({ clock, size }: Props) {
  const top = largest([...clock.slots.map((slot) => slot.parts.reduce((sum, part) => sum + part.n, 0)), ...clock.usual.map((hour) => hour.n * clock.days)])
  const usual = clock.usual.map((written, hour) => point(INNER + ((written.n * clock.days) / top) * LONG, turn((hour + 0.5) / clock.usual.length)))
  const [now, hand] = [turn(clock.now), OUTER + 6]
  const [x, y] = point(hand, now)
  const marks = [
    ...bars(clock, top),
    ...ticks(clock.turns, TURN),
    ...ticks(clock.stops, STOP),
    { d: '', hit: circle(x, y, 12), fill: '#fff', hover: `Now, ${clock.now_said}`, x, y },
  ]
  return (
    <Chart
      label={`The ${clock.said} as a clock: ${clock.written.short} tokens written, ${clock.times.counted}${clock.days > 1 ? ' on average' : ''}, ${clock.turns.said}, ${clock.stops.said}`}
      width={SIDE}
      height={SIDE}
      marks={marks}
      under={<Face />}
    >
      <path d={`M${usual.map((at) => at.join(' ')).join('L')}Z`} className="clock-usual" />
      <circle cx={MIDDLE} cy={MIDDLE} r={INNER} fill="none" stroke="#5B7BE0" />
      <Lines of={clock.turns} reach={TURN} name="clock-turns" />
      <Lines of={clock.stops} reach={STOP} name="clock-stops" />
      <path d={`M${point(INNER - 24, now).join(' ')}L${x} ${y}`} className="clock-hand" />
      <circle className="pulse" cx={x} cy={y} r="6" fill="#3DDC84" />
      <circle cx={x} cy={y} r="5" fill="#3DDC84" stroke="#fff" strokeWidth="2" />
      <g textAnchor="middle">
        <text x={MIDDLE} y={MIDDLE - 34} className="clock-name">
          TOKENS WRITTEN · {clock.range}
        </text>
        <text x={MIDDLE} y={MIDDLE + 16} className="clock-written">
          {figure(size, clock.written).short}
        </text>
        <text x={MIDDLE} y={MIDDLE + 42} className="clock-times">
          {size === 'one' && clock.times.one !== null ? clock.times.one : clock.times.counted}
        </text>
        {clock.days > 1 && (
          <text x={MIDDLE} y={MIDDLE + 60} className="clock-average">
            on average
          </text>
        )}
      </g>
    </Chart>
  )
}

/** What stands under the bars: the ground, the half of the longest bar, and the hours. */
function Face() {
  return (
    <>
      <circle cx={MIDDLE} cy={MIDDLE} r={OUTER} fill="#0A1A58" fillOpacity="0.55" stroke="#2C459F" strokeOpacity="0.6" />
      <circle cx={MIDDLE} cy={MIDDLE} r={INNER + LONG / 2} fill="none" stroke="#2C459F" strokeOpacity="0.45" strokeDasharray="2 5" />
      {HOURS.map((hour) => {
        const at = turn(hour / 24)
        const [x, y] = point(OUTER + 24, at)
        return (
          <g key={hour}>
            <path d={line([OUTER + 2, OUTER + 9], at)} stroke="#B9C8F7" />
            <text x={x} y={y + 4} textAnchor="middle" className="clock-hour">
              {String(hour).padStart(2, '0')}
            </text>
          </g>
        )
      })}
    </>
  )
}

/** The bars: in each quarter hour the models one on the other, the oldest dim, the newest bright. */
function bars(clock: DayClock, top: number): Mark[] {
  return clock.slots.flatMap((slot) => {
    const [from, to] = [turn(slot.at) + GAP, turn(slot.at + clock.slot) - GAP]
    let sum = 0
    return slot.parts.map((part): Mark => {
      const inner = INNER + (sum / top) * LONG
      sum += part.n
      const outer = INNER + (sum / top) * LONG
      const [x, y] = point(outer, (from + to) / 2)
      return { d: piece([inner, outer], [from, to]), fill: part.colour, opacity: 0.5 + 0.5 * slot.age, hover: `${slot.when}: ${part.model} ${part.said}`, x, y, glows: true }
    })
  })
}

/** What the pointer finds of ticks, which are drawn as lines. */
function ticks(of: ClockTicks, reach: [number, number]): Mark[] {
  return of.ticks.map((tick): Mark => {
    const at = turn(tick.at)
    const [x, y] = point(reach[1], at)
    return { d: '', hit: piece(reach, [at - NEAR, at + NEAR]), fill: '#fff', hover: `${tick.when}: ${tick.said}`, x, y }
  })
}

/** The ticks: the more of its kind one stands for, the brighter. */
function Lines({ of, reach, name }: { of: ClockTicks; reach: [number, number]; name: string }) {
  return (
    <g className={name}>
      {of.ticks.map((tick, place) => (
        <path key={place} d={line(reach, turn(tick.at))} opacity={0.25 + 0.75 * tick.part} />
      ))}
    </g>
  )
}

/** The angle of a share of the day; midnight is at the top. */
function turn(share: number): number {
  return (share * 2 - 0.5) * Math.PI
}

function point(r: number, at: number): [number, number] {
  return [round(MIDDLE + r * Math.cos(at)), round(MIDDLE + r * Math.sin(at))]
}

function round(n: number): number {
  return Math.round(n * 10) / 10
}

function line([inner, outer]: [number, number], at: number): string {
  return `M${point(inner, at).join(' ')}L${point(outer, at).join(' ')}`
}

/** A piece of a ring. */
function piece([inner, outer]: [number, number], [from, to]: [number, number]): string {
  const at = (r: number, angle: number) => point(r, angle).join(' ')
  return `M${at(inner, from)}L${at(outer, from)}A${outer} ${outer} 0 0 1 ${at(outer, to)}L${at(inner, to)}A${inner} ${inner} 0 0 0 ${at(inner, from)}Z`
}
