import type { Band } from '../generated/Band'
import type { Node } from '../generated/Node'
import type { Side } from '../generated/Side'
import { address } from '../parts/Opens'
import { figure, type Size } from '../size'
import { Chart, type Mark } from './Chart'
import { box } from './shapes'

const WIDTH = 1296
/** The left edge of each column, and how wide its places are. */
const COLUMNS = [250, 640, 1040]
const PLACE = 14
const GAP = 15
/** How tall the tallest column is. */
const TALL = 470
/** A place with few tokens is still a line, and so is a band. */
const LEAST_PLACE = 1.5
const LEAST_BAND = 0.6
/** A place lower than this has its name and its number in one row. */
const TWO_ROWS = [30, 26, 30]
const PRODUCT = '#EAF0FF'
/** Names stand on the bands, so each has an edge in the card's colour. */
const EDGE = '#0E2272'

type Placed = Node & { column: number; x: number; y: number; tall: number }
type Drawn = { mark: Mark; light: string | null; wide: number }

/** Bands from each product to each model and on to each kind of token, as wide as their tokens as counted. */
export function FlowChart({ side, size }: { side: Side; size: Size }) {
  const columns = place(side)
  const drawn = bands(side.bands, columns)
  const places = columns.flat().map(
    (node): Mark => ({
      d: box(node.x, node.y, PLACE, node.tall),
      hit: box(node.x - 6, node.y - 5, PLACE + 12, node.tall + 10),
      fill: node.colour ?? PRODUCT,
      hover: node.hover,
      x: node.x + PLACE / 2,
      y: node.y,
      opens: address(node.opens),
    }),
  )
  const height = Math.max(...columns.flat().map((node) => node.y + node.tall), 0) + 12
  return (
    <Chart
      label={`Where the tokens went in 7 days, by tokens ${side.name.toLowerCase()}: from product through model and effort to the kind of token`}
      width={WIDTH}
      height={height}
      marks={[...drawn.map((one) => one.mark), ...places]}
      minWidth={900}
    >
      {drawn.map((one, index) => one.light && <path key={index} className="flowing" d={one.light} strokeWidth={Math.min(Math.max(one.wide * 0.35, 1.6), 4)} />)}
      {columns.flat().map((node) => (
        <Name key={`${node.column} ${node.name}`} node={node} amount={figure(size, node.tokens).short} />
      ))}
    </Chart>
  )
}

/** Each place of each column that has tokens, from the top, all on one scale. */
function place(side: Side): Placed[][] {
  const held = side.columns.map((column) => column.filter((node) => node.tokens.n > 0))
  const most = Math.max(...held.map((column) => column.length), 1)
  const scale = (TALL - GAP * (most - 1)) / (side.whole.n || 1)
  return side.columns.map((column, index) => {
    let y = 0
    return column.map((node) => {
      const tall = node.tokens.n > 0 ? Math.max(node.tokens.n * scale, LEAST_PLACE) : 0
      const placed = { ...node, column: index, x: COLUMNS[index] ?? 0, y, tall }
      if (tall > 0) y += tall + GAP
      return placed
    })
  })
}

/** The bands, each beside the one before at both of its ends; and the line light runs along. */
function bands(all: Band[], columns: Placed[][]): Drawn[] {
  const used = new Map<Placed, { out: number; into: number }>()
  const at = (node: Placed) => {
    const held = used.get(node) ?? { out: 0, into: 0 }
    used.set(node, held)
    return held
  }
  const ordered = [...all].sort((a, b) => a.column - b.column || a.from - b.from || a.to - b.to)
  return ordered.flatMap((band): Drawn[] => {
    const [from, to] = [columns[band.column]?.[band.from], columns[band.column + 1]?.[band.to]]
    if (!from || !to || band.tokens <= 0 || from.tokens.n <= 0 || to.tokens.n <= 0) return []
    const left = Math.max((band.tokens / from.tokens.n) * from.tall, LEAST_BAND)
    const right = Math.max((band.tokens / to.tokens.n) * to.tall, LEAST_BAND)
    const [y0, y1] = [from.y + at(from).out, to.y + at(to).into]
    at(from).out += left
    at(to).into += right
    const [x0, x1] = [from.x + PLACE, to.x]
    const middle = (x0 + x1) / 2
    const model = band.column === 0 ? to : from
    const mark: Mark = {
      d: `M${x0} ${y0}C${middle} ${y0} ${middle} ${y1} ${x1} ${y1}V${y1 + right}C${middle} ${y1 + right} ${middle} ${y0 + left} ${x0} ${y0 + left}Z`,
      fill: model.colour ?? PRODUCT,
      opacity: band.is_live ? 0.62 : 0.42,
      hover: band.hover,
      x: middle,
      y: (y0 + y1 + left) / 2,
    }
    const light = `M${x0} ${y0 + left / 2}C${middle} ${y0 + left / 2} ${middle} ${y1 + right / 2} ${x1} ${y1 + right / 2}`
    return [{ mark, light: band.is_live ? light : null, wide: Math.min(left, right) }]
  })
}

/** The name of a place and its tokens: left of a product, right of a model and of a kind. */
function Name({ node, amount }: { node: Placed; amount: string }) {
  if (node.tall <= 0) return null
  const isLeft = node.column === 0
  const x = isLeft ? node.x - 10 : node.x + PLACE + 9
  const middle = node.y + node.tall / 2
  const said = node.column === 2 ? `${amount} · ${node.said}` : amount
  const anchor = isLeft ? 'end' : 'start'
  if (node.tall < (TWO_ROWS[node.column] ?? 0)) {
    return (
      <text x={x} y={middle + 4} textAnchor={anchor} className="place small-place" stroke={EDGE}>
        {`${node.name} · ${said}`}
      </text>
    )
  }
  return (
    <g textAnchor={anchor}>
      <text x={x} y={middle - 1} className="place" stroke={EDGE}>
        {node.name}
      </text>
      <text x={x} y={middle + 15} className="place-said" stroke={EDGE}>
        {said}
      </text>
    </g>
  )
}
