import type { Spoke } from '../generated/Spoke'
import { Chart, type Mark } from './Chart'
import { circle } from './shapes'

const [WIDTH, HEIGHT] = [620, 340]
/** The middle, and how long a spoke is. */
const [CX, CY, LONG] = [310, 170, 104]
/** A name longer than this stands in two rows. */
const ONE_ROW = 18
const DEEP = '#0A1A58'
const LINE = '#2C459F'

type Props = { spokes: Spoke[]; usualAt: number; opens: string | null }

/** The last 24 hours against the usual day, a spoke for each measure, the points joined to one shape. */
export function Radar({ spokes, usualAt, opens }: Props) {
  const count = Math.max(spokes.length, 1)
  const turn = (place: number) => ((-90 + (place * 360) / count) * Math.PI) / 180
  const at = (share: number, place: number): [number, number] => [CX + share * LONG * Math.cos(turn(place)), CY + share * LONG * Math.sin(turn(place))]
  const ring = (share: number) => spokes.map((_, place) => at(share, place).join(',')).join(' ')
  const points = spokes.flatMap((spoke, place) => (spoke.at === null ? [] : [at(spoke.at, place)]))
  const marks = spokes.map((spoke, place): Mark => {
    const [x, y] = at(spoke.at ?? 1, place)
    return { d: '', hit: circle(x, y, 13), fill: '#fff', hover: spoke.hover, x, y }
  })
  return (
    <Chart label="The last 24 hours against your usual day, on eight measures" width={WIDTH} height={HEIGHT} marks={marks} opens={opens}>
      <polygon points={ring(1)} fill={DEEP} fillOpacity="0.5" stroke={LINE} strokeOpacity="0.5" />
      <polygon points={ring((1 + usualAt) / 2)} fill="none" stroke={LINE} strokeOpacity="0.4" />
      <polygon points={ring(usualAt)} fill="none" stroke="#fff" strokeOpacity="0.95" strokeWidth="1.6" strokeDasharray="4 4" />
      {spokes.map((_, place) => (
        <path key={place} d={`M${CX} ${CY}L${at(1, place).join(' ')}`} stroke={LINE} strokeOpacity="0.5" />
      ))}
      <polygon points={points.map((point) => point.join(',')).join(' ')} className="shape" />
      {spokes.map((spoke, place) => {
        if (spoke.at === null) return null
        const [x, y] = at(spoke.at, place)
        // What is more than the spoke holds stands at its edge, as a ring.
        return spoke.is_over ? (
          <circle key={place} cx={x} cy={y} r="5.5" fill={DEEP} stroke="#fff" strokeWidth="2.4" />
        ) : (
          <circle key={place} cx={x} cy={y} r="4.5" fill="#fff" stroke={DEEP} strokeWidth="2" />
        )
      })}
      {spokes.map((spoke, place) => (
        <Name key={spoke.name} spoke={spoke} turn={turn(place)} />
      ))}
    </Chart>
  )
}

/** The name of a measure at the end of its spoke, its number and how many usual days that is. */
function Name({ spoke, turn }: { spoke: Spoke; turn: number }) {
  const [across, down] = [Math.cos(turn), Math.sin(turn)]
  const [x, y] = [CX + (LONG + 16) * across, CY + (LONG + 16) * down]
  const anchor = across > 0.3 ? 'start' : across < -0.3 ? 'end' : 'middle'
  const rows = inRows(spoke.name)
  const shift = down < -0.9 ? -10 : down > 0.9 ? 10 : 0
  const first = y - (rows.length * 14 + 18) / 2 + 11 + shift
  return (
    <g textAnchor={anchor}>
      {rows.map((row, place) => (
        <text key={row} x={x} y={first + place * 14} className="spoke-name">
          {row}
        </text>
      ))}
      <text x={x} y={first + rows.length * 14 + 4} className="spoke-word">
        {spoke.word}
        <tspan>{` · ${spoke.said}`}</tspan>
      </text>
    </g>
  )
}

/** A long name in two rows of about the same length. */
function inRows(name: string): string[] {
  const words = name.split(' ')
  if (name.length <= ONE_ROW) return [name]
  let cut = words.length
  for (let place = 1; place < words.length; place += 1) {
    if (words.slice(0, place).join(' ').length >= name.length / 2 - 2) {
      cut = place
      break
    }
  }
  return cut < words.length ? [words.slice(0, cut).join(' '), words.slice(cut).join(' ')] : [name]
}
