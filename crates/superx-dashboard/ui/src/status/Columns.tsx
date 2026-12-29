import { Colours } from './Colours'
import { LINE, short } from './draw'

export type Series = { name: string; colour: string; values: number[]; isDown?: boolean }
export type Over = { name: string; colour: string; values: number[]; unit?: string; isStepped?: boolean }

type Props = { names: string[]; series: Series[]; line?: Over; height?: number }

const WIDTH = 620
const LEFT = 40
const BOTTOM = 22
const TOP = 10

const sum = (series: Series[], at: number) => series.reduce((all, one) => all + (one.values[at] ?? 0), 0)

/** Columns over time, one on another, those that go down under the line; and a line over them on its own scale. */
export function Columns({ names, series, line, height = 190 }: Props) {
  const wide = (WIDTH - LEFT - 8) / Math.max(names.length, 1)
  const ups = series.filter((one) => !one.isDown)
  const downs = series.filter((one) => one.isDown)
  const mostUp = Math.max(...names.map((_, at) => sum(ups, at)), 1)
  const mostDown = Math.max(...names.map((_, at) => sum(downs, at)), 0)
  const scale = (height - BOTTOM - TOP) / (mostUp + mostDown)
  const base = TOP + mostUp * scale
  const isNamed = (at: number) => names.length < 14 || at % 3 === 1
  const colours: [string, string][] = series.map((one) => [one.colour, one.name])
  if (line) colours.push([line.colour, `${line.name} (line)`])
  return (
    <>
      <svg viewBox={`0 0 ${WIDTH} ${height}`} width="100%" role="img" aria-label={colours.map(([, name]) => name).join(', ')}>
        {[0, 0.5, 1].map((part) => (
          <g key={part}>
            <line x1={LEFT} x2={WIDTH} y1={base - mostUp * part * scale} y2={base - mostUp * part * scale} stroke={LINE} />
            <text x={LEFT - 6} y={base - mostUp * part * scale + 4} textAnchor="end">
              {short(mostUp * part)}
            </text>
          </g>
        ))}
        {names.map((name, at) => {
          const width = Math.max(Math.min(wide - 4, 46), 1)
          const x = LEFT + at * wide + (wide - width) / 2
          return (
            <g key={at}>
              <Stack name={name} of={ups} at={at} box={{ x, width, scale, base }} />
              <Stack name={name} of={downs} at={at} box={{ x, width, scale, base }} />
              {isNamed(at) && (
                <text x={x + width / 2} y={height - 5} textAnchor="middle">
                  {name}
                </text>
              )}
            </g>
          )
        })}
        {line && <Drawn line={line} names={names} wide={wide} high={mostUp * scale * 0.92} base={base} />}
      </svg>
      <Colours of={colours} />
    </>
  )
}

type Box = { x: number; width: number; scale: number; base: number }

function Stack({ name, of, at, box }: { name: string; of: Series[]; at: number; box: Box }) {
  let far = 0
  return of.map((one) => {
    const value = one.values[at] ?? 0
    const high = value * box.scale
    if (high <= 0) return null
    const before = far
    far += high
    return (
      <rect
        key={one.name}
        x={box.x}
        y={one.isDown ? box.base + before + 1 : box.base - far}
        width={box.width}
        height={Math.max(one.isDown ? high : high - 1, 1.5)}
        rx="2"
        fill={one.colour}
      >
        <title>{`${name} · ${one.name}: ${short(value)}`}</title>
      </rect>
    )
  })
}

type DrawnProps = { line: Over; names: string[]; wide: number; high: number; base: number }

/** The line, and at its highest point its number. */
function Drawn({ line, names, wide, high, base }: DrawnProps) {
  const most = Math.max(...line.values, 1)
  const unit = line.unit ?? ''
  const points = line.values.map((value, at) => ({
    x: LEFT + at * wide + wide / 2,
    y: base - (value / most) * high,
    value,
    name: names[at] ?? '',
  }))
  const stepped = points.map((p, at) => `${at ? 'L' : 'M'}${p.x - wide / 2} ${p.y}L${p.x + wide / 2} ${p.y}`)
  const straight = points.map((p, at) => `${at ? 'L' : 'M'}${p.x} ${p.y}`)
  const top = points.find((point) => point.value === Math.max(...line.values) && point.value > 0)
  return (
    <>
      <path d={(line.isStepped ? stepped : straight).join('')} fill="none" stroke={line.colour} strokeWidth="2.2" />
      {points.map((point, at) => (
        <circle key={at} cx={point.x} cy={point.y} r="3.6" fill={line.colour} stroke="#10267A">
          <title>{`${point.name} · ${line.name}: ${short(point.value)}${unit}`}</title>
        </circle>
      ))}
      {top && (
        <text x={top.x + 7} y={top.y + 4} style={{ fill: line.colour, fontWeight: 700 }}>
          {short(top.value)}
          {unit}
        </text>
      )}
    </>
  )
}
