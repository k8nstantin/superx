import type { ReactNode } from 'react'

/** One row of a table; with an address, a click on it opens that. */
export type Line = { key: string; opens?: string; cells: ReactNode[] }

type Props = {
  head: string[]
  lines: Line[]
  /** The columns, from 1 on, whose words stand at the left. */
  left?: number[]
}

/** A table: the first column at the left, numbers at the right. */
export function Grid({ head, lines, left = [] }: Props) {
  const side = (place: number) => (place === 0 || left.includes(place) ? undefined : 'r')
  if (lines.length === 0) return <span className="s-cap">None.</span>
  return (
    <div className="s-scroll">
      <table className="s-grid-table">
        <thead>
          <tr>
            {head.map((name, place) => (
              <th key={place} className={side(place)}>
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {lines.map((line) => (
            <OneLine key={line.key} line={line} side={side} />
          ))}
        </tbody>
      </table>
    </div>
  )
}

function OneLine({ line, side }: { line: Line; side: (place: number) => string | undefined }) {
  const { opens } = line
  const cells = line.cells.map((cell, place) => (
    <td key={place} className={side(place)}>
      {place === 0 && opens !== undefined ? (
        <a className="s-session" href={opens} onClick={(click) => click.stopPropagation()}>
          {cell}
        </a>
      ) : (
        cell
      )}
    </td>
  ))
  if (opens === undefined) return <tr>{cells}</tr>
  return (
    <tr className="s-go" onClick={() => window.location.assign(opens)}>
      {cells}
    </tr>
  )
}

/** A name after a square of its colour. */
export function Coloured({ colour, children }: { colour: string | null; children: ReactNode }) {
  return (
    <>
      {colour !== null && <i className="s-key-dot" style={{ background: colour }} />}
      {children}
    </>
  )
}
