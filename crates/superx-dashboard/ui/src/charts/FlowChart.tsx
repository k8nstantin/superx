import type { Flow } from '../generated/Flow'
import type { Node } from '../generated/Node'
import { Chart, type Mark } from './Chart'
import { box, largest } from './shapes'

const WIDTH = 1248
/** The left edge of each column, and how wide its places are. */
const COLUMNS = [200, 600, 1010]
const PLACE = 12
const GAP = 16
const LEAST_HEIGHT = 470
/** A place without a cost to speak of is still a line. */
const LEAST_PLACE = 1.5
const PRODUCT = '#F4F7FF'
/** Names stand on the bands, so each has an edge in the card's colour. */
const EDGE = '#10267A'

type Placed = Node & { x: number; y: number; tall: number }

/** Bands from each product to each model and on to each kind of token. */
export function FlowChart({ flow }: { flow: Flow }) {
  const most = Math.max(...flow.columns.map((column) => column.length))
  const height = Math.max(LEAST_HEIGHT, most * (GAP + 6))
  const columns = place(flow.columns, height)
  const places = columns.flat().map(
    (node): Mark => ({
      d: box(node.x, node.y, PLACE, node.tall),
      hit: box(node.x - 6, node.y - 5, PLACE + 12, node.tall + 10),
      fill: node.colour ?? PRODUCT,
      hover: node.hover,
      x: node.x + PLACE / 2,
      y: node.y,
    }),
  )
  return (
    <Chart
      label="Tokens by estimated cost: product, model and effort, kind of token"
      width={WIDTH}
      height={height}
      marks={[...bands(flow, columns), ...places]}
      minWidth={900}
    >
      {columns.map((column, index) => column.map((node) => <Name key={node.name} node={node} isLeft={index === 0} />))}
    </Chart>
  )
}

/** Each place of each column, the columns in the middle, all on one scale. */
function place(columns: Node[][], height: number): Placed[][] {
  const room = (column: Node[]) => height - 20 - GAP * (column.length - 1) - LEAST_PLACE * column.length
  const cost = (column: Node[]) => largest([column.reduce((sum, node) => sum + node.cost.n, 0)])
  const scale = Math.min(...columns.map((column) => room(column) / cost(column)))
  return columns.map((column, index) => {
    const talls = column.map((node) => Math.max(node.cost.n * scale, LEAST_PLACE))
    const all = talls.reduce((sum, tall) => sum + tall, GAP * (column.length - 1))
    let y = (height - all) / 2
    return column.map((node, row) => {
      const placed = { ...node, x: COLUMNS[index] ?? 0, y, tall: talls[row] ?? LEAST_PLACE }
      y += placed.tall + GAP
      return placed
    })
  })
}

/** The bands, each beside the one before at both of its ends. */
function bands(flow: Flow, columns: Placed[][]): Mark[] {
  const used = new Map<Placed, { out: number; into: number }>()
  const at = (node: Placed) => used.get(node) ?? used.set(node, { out: 0, into: 0 }).get(node)!
  return flow.bands.flatMap((band): Mark[] => {
    const [from, to] = [columns[band.column]?.[band.from], columns[band.column + 1]?.[band.to]]
    if (!from || !to) return []
    const [left, right] = [(band.cost / from.cost.n) * from.tall, (band.cost / to.cost.n) * to.tall]
    const [y0, y1] = [from.y + at(from).out, to.y + at(to).into]
    at(from).out += left
    at(to).into += right
    const [x0, x1] = [from.x + PLACE, to.x]
    const middle = (x0 + x1) / 2
    const model = band.column === 0 ? to : from
    return [
      {
        d: `M${x0} ${y0}C${middle} ${y0} ${middle} ${y1} ${x1} ${y1}V${y1 + right}C${middle} ${y1 + right} ${middle} ${y0 + left} ${x0} ${y0 + left}Z`,
        fill: model.colour ?? PRODUCT,
        opacity: 0.5,
        hover: band.hover,
        x: middle,
        y: (y0 + y1 + left) / 2,
      },
    ]
  })
}

function Name({ node, isLeft }: { node: Placed; isLeft: boolean }) {
  return (
    <text
      x={isLeft ? node.x - 10 : node.x + PLACE + 8}
      y={node.y + node.tall / 2 + 4.5}
      textAnchor={isLeft ? 'end' : 'start'}
      className="place"
      stroke={EDGE}
    >
      {node.name}
      <tspan>{`  ${node.said}`}</tspan>
    </text>
  )
}
