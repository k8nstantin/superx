import type { Dayed } from '../generated/Dayed'
import { figure, type Size } from '../size'
import { Chart, type Mark } from './Chart'
import { box, largest } from './shapes'

const WIDTH = 620
/** The edges of the days, the bars of the lines, the row of the days' names and the bars of the tokens. */
const [X0, X1] = [8, 612]
const [TOP, LINE_AT, TOKENS_AT, BOTTOM] = [30, 142, 166, 276]
/** A day is named on every seventh, and on the last. */
const NAMED_EVERY = 7
const CARD = '#10267A'

type Props = { days: Dayed[]; size: Size; opens: string | null }

/** For each day the lines that landed and stayed, above the tokens written that day by model. */
export function ValueChart({ days, size, opens }: Props) {
  const step = (X1 - X0) / Math.max(days.length, 1)
  const wrote = (day: Dayed) => day.wrote.map((part) => ({ ...part, n: figure(size, part.tokens).n }))
  const most = largest(days.map((day) => day.lines ?? 0))
  const mostWritten = largest(days.map((day) => wrote(day).reduce((sum, part) => sum + part.n, 0)))
  const marks = days.map(
    (day, place): Mark => ({ d: '', hit: box(X0 + place * step, TOP, step, BOTTOM - TOP), fill: '#fff', hover: day.hover, x: X0 + (place + 0.5) * step, y: TOP + 30 }),
  )
  return (
    <Chart
      label="30 days: the lines that landed and stayed each day, above the tokens written that day by model"
      width={WIDTH}
      height={BOTTOM + 20}
      marks={marks}
      opens={opens}
    >
      {days.map((day, place) => {
        const [x, wide, isLast] = [X0 + place * step + 2.5, step - 5, place === days.length - 1]
        const tall = day.lines === null ? 0 : Math.max((day.lines / most) * (LINE_AT - TOP), 2)
        let y = TOKENS_AT
        return (
          <g key={place}>
            {tall > 0 && (
              <rect x={x} y={LINE_AT - tall} width={wide} height={tall} rx="3" fill="#fff" fillOpacity={isLast ? 1 : 0.72} className={isLast ? 'glow' : undefined} />
            )}
            {day.is_cut && (
              <path
                d={`M${x - 2} ${LINE_AT - tall + 12}l${wide + 4} -6M${x - 2} ${LINE_AT - tall + 18}l${wide + 4} -6`}
                stroke={CARD}
                strokeWidth="2.5"
                fill="none"
              />
            )}
            {day.is_out && <path d={`M${x} ${LINE_AT - 9}h${wide}l${-wide / 2} 8Z`} fill="none" stroke="#B9C8F7" strokeWidth="1.4" strokeLinejoin="round" />}
            {wrote(day).map((part) => {
              const high = (part.n / mostWritten) * (BOTTOM - TOKENS_AT)
              const top = y
              y += high
              return high > 0 && <rect key={part.name} x={x} y={top} width={wide} height={Math.max(high - 1.5, 1)} rx="2" fill={part.colour} fillOpacity={isLast ? 1 : 0.85} />
            })}
            {(place % NAMED_EVERY === 1 || isLast) && (
              <text x={x + wide / 2} y={(LINE_AT + TOKENS_AT) / 2 + 4} textAnchor="middle" className={isLast ? 'day last' : 'day'}>
                {day.when}
              </text>
            )}
          </g>
        )
      })}
      <text x={X0 + 2} y={TOP - 16} className="corner">
        LINES THAT LANDED AND STAYED ↑
      </text>
      <text x={X0 + 2} y={BOTTOM + 16} className="corner">
        TOKENS WRITTEN ↓
      </text>
    </Chart>
  )
}
