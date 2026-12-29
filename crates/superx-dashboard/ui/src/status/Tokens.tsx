import { useState } from 'react'
import type { Consumption } from '../generated/Consumption'
import type { Stats } from '../generated/Stats'
import type { Used } from '../generated/Used'
import { useSize } from '../size'
import { Card } from './Card'
import { Colours } from './Colours'
import { short, tokens } from './draw'
import { Coloured, Grid } from './Grid'
import { Keys } from './Keys'
import { Seg } from './Seg'

/** The span and the rows that stand first: a week, by model. */
const FIRST_SPAN = 1

/** What was used and what left this machine. */
export function Tokens({ stats, said, used }: { stats: Stats; said: string; used: Consumption | null }) {
  const { size } = useSize()
  const { totals, exposure } = stats
  return (
    <div className="s-part">
      <h2>Tokens</h2>
      <div className="s-grid">
        <Card title="Every token" span={5} of={said}>
          <Keys
            of={[
              ['Read from the cache', tokens(size, exposure.cached)],
              ['Stored', tokens(size, exposure.stored)],
              ['Sent new', tokens(size, exposure.fresh)],
              ['Written', tokens(size, totals.all.written)],
            ]}
          />
        </Card>
        <Card title="What left this machine" span={7} of={said}>
          <Keys
            of={[
              ['Sent fresh', tokens(size, exposure.fresh)],
              ['Stored at the provider', tokens(size, exposure.stored)],
              ['Served back', tokens(size, exposure.cached)],
              ['Text of files', `${short(exposure.bytes)}B`],
              ['Files read', exposure.files, `of ${exposure.products} products`],
              ['Attachments', exposure.attached],
            ]}
          />
        </Card>
        {used && <Consumed used={used} />}
      </div>
    </div>
  )
}

function Consumed({ used }: { used: Consumption }) {
  const { size } = useSize()
  const [span, setSpan] = useState(FIRST_SPAN)
  const [by, setBy] = useState(0)
  const rows = used.spans[span]?.tables[by] ?? []
  const most = Math.max(...rows.map((row) => row.written.n), 1)
  const switches = (
    <span className="s-switches">
      <Seg name="Span" of={used.spans.map((one) => one.name)} chosen={span} choose={setSpan} />
      <Seg name="Rows by" of={used.by} chosen={by} choose={setBy} />
    </span>
  )
  return (
    <Card title="Consumption" span={12} of={switches}>
      <Grid
        head={[used.by[by] ?? '', 'Tokens written', '', 'In one size', 'Read', 'Stored', 'Time']}
        left={[1]}
        lines={rows.map((row, place) => ({
          key: `${place} ${row.name}`,
          cells: [
            <Coloured colour={row.colour}>
              <span title={row.name}>{row.name}</span>
            </Coloured>,
            <Parts row={row} most={most} />,
            <b>{row.written.short}</b>,
            row.written.one ? row.written.one.short : 'size not known',
            tokens(size, row.read),
            row.stored.short,
            row.time.short,
          ],
        }))}
      />
      <Colours of={used.kinds.map((kind) => [kind.colour, kind.name])} />
    </Card>
  )
}

function Parts({ row, most }: { row: Used; most: number }) {
  return (
    <span className="s-lane s-parts">
      {row.written_parts.map((part) => (
        <i key={part.hover} style={{ width: `${(part.n / most) * 100}%`, background: part.colour }} title={part.hover} />
      ))}
    </span>
  )
}
