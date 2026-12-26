import type { Flow } from '../generated/Flow'
import { FlowChart } from '../charts/FlowChart'
import { AsTable } from '../parts/AsTable'
import { Legend } from '../parts/Legend'
import { Section } from '../parts/Section'

const COLUMNS = ['Product', 'Model and effort', 'Kind of token']

/** From product, through model and effort, to the kind of token. */
export function FlowSection({ flow }: { flow: Flow }) {
  const rows = flow.columns.flatMap((column, index) =>
    column.map((node) => [COLUMNS[index] ?? '', node.name, node.tokens, node.said]),
  )
  return (
    <Section title="Where the tokens went, 7 days" line={flow.line}>
      <div className="scroll">
        <FlowChart flow={flow} />
      </div>
      <Legend kinds={flow.legend} />
      {flow.left_out && <p className="small">{flow.left_out}</p>}
      <AsTable head={['Of', 'Name', 'Tokens', 'Estimated cost']} rows={rows} />
    </Section>
  )
}
