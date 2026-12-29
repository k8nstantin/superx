import { useState } from 'react'
import type { Flow } from '../generated/Flow'
import { FlowChart } from '../charts/FlowChart'
import { AsTable } from '../parts/AsTable'
import { Num } from '../parts/Num'
import { Section } from '../parts/Section'
import { Switch } from '../parts/Switch'
import { figure, useSize } from '../size'

const COLUMNS = ['Product', 'Model and effort', 'Kind of token']

/** Where the tokens went: from product, through model and effort, to the kind of token; `isAlone` is the picture alone. */
export function FlowSection({ flow, isAlone = false }: { flow: Flow; isAlone?: boolean }) {
  const { size } = useSize()
  const [chosen, setChosen] = useState(0)
  const side = flow.sides[chosen] ?? flow.sides[0]
  if (!side) return null
  const rows = side.columns.flatMap((column, index) =>
    column.map((node) => [COLUMNS[index] ?? '', node.name, figure(size, node.tokens).short, node.said]),
  )
  const right = (
    <>
      {side.bands.some((band) => band.is_live) && (
        <div className="legend">
          <span>
            <span className="dotted" />
            running now
          </span>
        </div>
      )}
      <Switch name="What the width is" of={flow.sides.map((one) => one.name)} chosen={chosen} choose={setChosen} />
    </>
  )
  const title = (
    <>
      Where the tokens went · 7 days · <Num of={side.whole} /> {side.name.toLowerCase()}
    </>
  )
  return (
    <Section title={title} right={right}>
      {side.whole.n > 0 ? (
        <div className="scroll">
          <FlowChart side={side} size={size} />
        </div>
      ) : (
        <p className="muted">No tokens in 7 days.</p>
      )}
      {!isAlone && <AsTable head={['Of', 'Name', `Tokens ${side.name.toLowerCase()}`, 'Share']} rows={rows} />}
    </Section>
  )
}
