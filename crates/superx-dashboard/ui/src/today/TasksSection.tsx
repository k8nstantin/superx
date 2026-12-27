import { useState } from 'react'
import type { Product } from '../generated/Product'
import type { Table } from '../generated/Table'
import { largest } from '../charts/shapes'
import { Legend } from '../parts/Legend'
import { Said } from '../parts/Said'
import { Section } from '../parts/Section'
import { StateDot } from '../parts/Sign'
import { TaskRow } from './TaskRow'

/** Work by product and task, each task opened by a click. */
export function TasksSection({ table, notKnown }: { table: Table; notKnown: string[] }) {
  const [isWhole, setWhole] = useState(false)
  const shown = table.products
    .map((product) => ({ ...product, tasks: product.tasks.filter((task) => isWhole || task.is_first) }))
    .filter((product) => product.tasks.length > 0)
  const most = largest(shown.flatMap((product) => product.tasks.map((task) => task.written.n)))
  return (
    <Section title="Work by product and task" id="work">
      <div className="scroll">
        <table className="tasks">
          <thead>
            <tr>
              <th scope="col">Task</th>
              <th scope="col">Stage</th>
              <th scope="col">Who is on it</th>
              <th scope="col">Tokens, 30 days</th>
              <th scope="col">Checked</th>
              <th scope="col" className="right">
                Lines that stayed
              </th>
            </tr>
          </thead>
          {shown.map((product) => (
            <Tasks key={product.name} product={product} most={most} />
          ))}
        </table>
      </div>
      {table.more && !isWhole && (
        <button type="button" className="quiet" onClick={() => setWhole(true)}>
          {table.more}
        </button>
      )}
      <div className="legends">
        <div className="legend">
          <StateDot state="running" />
          <StateDot state="paused" />
          <StateDot state="ended" />
        </div>
        <Legend kinds={table.legend} />
      </div>
      {notKnown.map((why) => (
        <p key={why} className="small">
          {why}
        </p>
      ))}
    </Section>
  )
}

function Tasks({ product, most }: { product: Product; most: number }) {
  return (
    <tbody>
      <tr>
        <th scope="rowgroup" colSpan={6} className="group">
          {product.name}{' '}
          <span className="small">
            <Said of={product.line} />
          </span>
        </th>
      </tr>
      {product.tasks.map((task) => (
        <TaskRow key={task.key} task={task} most={most} />
      ))}
    </tbody>
  )
}
