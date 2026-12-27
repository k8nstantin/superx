import { useState } from 'react'

/** The numbers of a chart, behind a button. */
export function AsTable({ head, rows }: { head: string[]; rows: string[][] }) {
  const [isOpen, setOpen] = useState(false)
  return (
    <div className="as-table">
      <button type="button" className="quiet" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>
        {isOpen ? 'Hide the table' : 'Show as a table'}
      </button>
      {isOpen && (
        <div className="scroll tall">
          <table>
            <thead>
              <tr>
                {head.map((name) => (
                  <th key={name} scope="col">
                    {name}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row, place) => (
                <tr key={place}>
                  {row.map((cell, column) => (
                    <td key={column}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  )
}
