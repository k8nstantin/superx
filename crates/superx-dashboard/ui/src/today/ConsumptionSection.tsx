import { useState } from 'react'
import type { Consumption } from '../generated/Consumption'
import { largest } from '../charts/shapes'
import { Legend } from '../parts/Legend'
import { Section } from '../parts/Section'
import { Switch } from '../parts/Switch'
import { type Longest, UsedRow } from './UsedRow'

const LINE =
  'Written, read and stored tokens weigh differently. The estimated cost puts them on one scale, from each model’s public rates. It is not your bill.'
/** Rows shown before the button for all of them. */
const FIRST = 12

/** What was used, by one thing at a time and over one span at a time. */
export function ConsumptionSection({ consumption }: { consumption: Consumption }) {
  const { by, spans, kinds } = consumption
  const [way, setWay] = useState(0)
  const [span, setSpan] = useState(0)
  const [isWhole, setWhole] = useState(false)
  const shown = spans[span]
  if (!shown) return null
  const rows = shown.tables[way] ?? []
  // The hours of a day belong together: all of them are shown.
  const isLong = !isWhole && by[way] !== 'Hour' && rows.length > FIRST
  const longest: Longest = {
    time: largest(rows.map((row) => row.time.n)),
    written: largest(rows.map((row) => row.written.n)),
    read: largest(rows.map((row) => row.read.n)),
    cost: largest(rows.map((row) => row.cost?.n ?? 0)),
  }
  return (
    <Section title={`Consumption: ${shown.whole}`} line={LINE}>
      <div className="switches">
        <Switch name="By" of={by} chosen={way} choose={setWay} />
        <Switch name="Over" of={spans.map((one) => one.name)} chosen={span} choose={setSpan} />
      </div>
      <div className="scroll">
        <table className="used">
          <thead>
            <tr>
              <th scope="col">{by[way]}</th>
              <th scope="col">Time</th>
              <th scope="col">Tokens written</th>
              <th scope="col">Tokens read</th>
              <th scope="col">Estimated cost</th>
            </tr>
          </thead>
          <tbody>
            {(isLong ? rows.slice(0, FIRST) : rows).map((row, place) => (
              <UsedRow key={`${way} ${row.name} ${place}`} used={row} longest={longest} isOpenFirst={way === 0} />
            ))}
          </tbody>
        </table>
      </div>
      {isLong && (
        <button type="button" className="quiet" onClick={() => setWhole(true)}>
          Show all
        </button>
      )}
      <Legend kinds={kinds} />
      {shown.left_out && <p className="small">{shown.left_out}</p>}
    </Section>
  )
}
