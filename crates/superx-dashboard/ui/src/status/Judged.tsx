import { useState } from 'react'
import type { Quality } from '../generated/Quality'
import { useSize } from '../size'
import { Card } from './Card'
import { Coloured, Grid } from './Grid'

/** How well the agents work: the numbers behind the picture of the models, behind a button. */
export function Judged({ quality }: { quality: Quality }) {
  const { size } = useSize()
  const [isOpen, setOpen] = useState(false)
  const button = (
    <button type="button" className="s-btn" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>
      {isOpen ? 'Hide the table' : 'Show as a table'}
    </button>
  )
  return (
    <Card title="How well the agents work" span={12} of={button}>
      {isOpen && (
        <Grid
          head={['Model and effort', 'Your turns', ...quality.columns]}
          lines={quality.rows.map((row) => ({
            key: row.name,
            cells: [
              <Coloured colour={row.colour}>
                {row.name}
                {row.is_too_few && <span className="s-cap"> too few turns</span>}
              </Coloured>,
              row.turns,
              ...row.cells.map((cell) => (size === 'one' && cell.one !== null ? cell.one : cell.said)),
            ],
          }))}
        />
      )}
    </Card>
  )
}
