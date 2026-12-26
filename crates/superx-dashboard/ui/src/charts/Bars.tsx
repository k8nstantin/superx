import type { Bar } from '../generated/Bar'
import { Chart, type Mark } from './Chart'
import { bar, box, largest } from './shapes'

type Props = {
  label: string
  bars: Bar[]
  colour: string
  /** The colour of the last bar, where it is another. */
  last?: string
  width: number
  height: number
  round: number
}

/** A row of thin bars on one line. */
export function Bars({ label, bars, colour, last, width, height, round }: Props) {
  const step = width / bars.length
  const top = largest(bars.map((one) => one.n ?? 0))
  const marks = bars.map((one, place): Mark => {
    const tall = ((one.n ?? 0) / top) * (height - 4)
    const x = place * step
    return {
      d: tall > 0 ? bar(x + 0.8, height - Math.max(tall, 1.5), step - 1.6, height, round) : '',
      hit: box(x, 0, step, height),
      fill: place === bars.length - 1 ? (last ?? colour) : colour,
      hover: `${one.when}: ${one.said}`,
      x: x + step / 2,
      y: height - tall,
    }
  })
  return (
    <Chart label={label} width={width} height={height} marks={marks}>
      <path d={`M0 ${height - 0.5}H${width}`} stroke="#2C459F" />
    </Chart>
  )
}
