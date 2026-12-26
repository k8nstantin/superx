import type { Quality } from '../generated/Quality'
import { largest } from '../charts/shapes'
import { Square } from '../parts/Legend'
import { Section } from '../parts/Section'

const LINE =
  '30 days. The models got different work, so this shows how each one behaves, not which one is better.'
/** The longest bar of a column leaves a little of its track. */
const FULL = 90

/** How each model and effort behaves, a bar beside each number. */
export function QualitySection({ quality }: { quality: Quality }) {
  const tops = quality.columns.map((_, column) => largest(quality.rows.map((row) => row.cells[column]?.n ?? 0)))
  return (
    <Section title="How well the agents work" line={LINE}>
      <div className="scroll">
        <table className="quality">
          <thead>
            <tr>
              <th scope="col">Model and effort</th>
              <th scope="col" className="right">
                Turns from you
              </th>
              {quality.columns.map((name) => (
                <th key={name} scope="col">
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {quality.rows.map((row) => (
              <tr key={row.name}>
                <th scope="row">
                  <span className="named">
                    <Square colour={row.colour} />
                    {row.name}
                  </span>
                </th>
                <td className="right">
                  {row.turns}
                  {row.is_too_few && <span className="small block">too few to judge</span>}
                </td>
                {row.cells.map((cell, column) => (
                  <td key={column}>
                    {cell.n === null ? (
                      <span className="small">{cell.said}</span>
                    ) : (
                      <span className="measure">
                        <b>{cell.said}</b>
                        <span className="track">
                          {cell.n > 0 && (
                            <span style={{ width: `${(cell.n / (tops[column] ?? 1)) * FULL}%`, background: '#8FB0FF' }} />
                          )}
                        </span>
                      </span>
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Section>
  )
}
