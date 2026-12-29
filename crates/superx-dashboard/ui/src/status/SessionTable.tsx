import type { NowRow as Row } from '../generated/NowRow'
import { NowRow } from './NowRow'

/** Its columns: the name, the width, and whether it stands at the right. */
const COLUMNS: { name: string; width: number; right?: boolean }[] = [
  { name: '', width: 24 },
  { name: 'Session', width: 186 },
  { name: 'Model', width: 116 },
  { name: 'Doing', width: 92 },
  { name: 'Context', width: 96 },
  { name: 'Files now', width: 142 },
  { name: 'Shipped', width: 156 },
  { name: 'Circling', width: 74, right: true },
  { name: 'Msgs', width: 50, right: true },
  { name: 'Lines +/−', width: 76, right: true },
  { name: 'Written', width: 112 },
  { name: 'Working', width: 70, right: true },
  { name: 'Fails', width: 46, right: true },
  { name: 'Idle', width: 44, right: true },
  { name: '', width: 16 },
]

/** Sessions, a row each: the table of Running now, and of every session. */
export function SessionTable({ rows }: { rows: Row[] }) {
  return (
    <table className="s-table">
      <thead>
        <tr>
          {COLUMNS.map((column, place) => (
            <th key={place} className={column.right ? 'r' : undefined} style={{ width: column.width }}>
              {column.name}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <NowRow key={row.session} row={row} />
        ))}
      </tbody>
    </table>
  )
}
