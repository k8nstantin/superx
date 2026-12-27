import type { Filled } from '../generated/Filled'
import type { Part } from '../generated/Part'
import { sentence, type Size } from '../size'
import { Chart, type Mark } from './Chart'
import { box, largest } from './shapes'

const WIDTH = 1248
const LEFT = 250
const RIGHT = 1238
const ROW = 74
/** From the top of a row to the line its shape stands on, and how tall it is. */
const LINE = 60
const TALL = 48

/** For each session a shape of its replies, as high as the context each read. */
export function FillChart({ sessions, size }: { sessions: Filled[]; size: Size }) {
  const top = largest(sessions.flatMap((one) => one.replies.map((reply) => reply.n)))
  const height = sessions.length * ROW + 22
  const marks = sessions.flatMap((one, row) => {
    const step = (RIGHT - LEFT) / one.replies.length
    return one.replies.map((reply, place): Mark => {
      const [x, y] = [LEFT + place * step, row * ROW + LINE - (reply.n / top) * TALL]
      return { d: '', hit: box(x, row * ROW + 8, step, LINE - 8), fill: reply.colour, hover: reply.hover, x: x + step / 2, y }
    })
  })
  return (
    <Chart label="Context read by each reply, last 24 hours" width={WIDTH} height={height} marks={marks} minWidth={900}>
      {sessions.map((one, row) => (
        <g key={row}>
          {shapes(one.replies, row * ROW + LINE, top).map((shape) => (
            <path key={shape.d} d={shape.d} fill={shape.colour} fillOpacity={0.85} />
          ))}
          <path d={`M${LEFT} ${row * ROW + LINE + 0.5}H${RIGHT}`} stroke="#2C459F" />
          <text x={0} y={row * ROW + 24} className="row-name">
            {one.name}
          </text>
          <text x={0} y={row * ROW + 41} className="row-line">
            {one.emptied}
          </text>
          <text x={0} y={row * ROW + 57} className="row-line">
            {sentence(size, one.stored)}
          </text>
        </g>
      ))}
      <text x={LEFT} y={height - 2} className="row-line">
        First reply
      </text>
      <text x={RIGHT} y={height - 2} textAnchor="end" className="row-line">
        Latest reply
      </text>
    </Chart>
  )
}

/** The replies of one model beside each other are one shape. */
function shapes(replies: Part[], bottom: number, top: number): { d: string; colour: string }[] {
  const step = (RIGHT - LEFT) / replies.length
  const drawn: { d: string; colour: string }[] = []
  replies.forEach((reply, place) => {
    const x = LEFT + place * step
    const steps = `V${bottom - (reply.n / top) * TALL}H${x + step}`
    const last = drawn.at(-1)
    if (last?.colour === reply.colour) last.d += steps
    else drawn.push({ d: `M${x} ${bottom}${steps}`, colour: reply.colour })
  })
  return drawn.map((shape) => ({ ...shape, d: `${shape.d}V${bottom}Z` }))
}
