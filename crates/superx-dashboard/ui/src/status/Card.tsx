import type { ReactNode } from 'react'

type Props = {
  title: string
  /** Of twelve columns, how many it takes. */
  span?: number
  /** What its numbers are of, at the right of the title. */
  of: ReactNode
  children: ReactNode
}

/** A card of the grid: a title, what it is of, and its picture. */
export function Card({ title, span = 4, of, children }: Props) {
  return (
    <div className="s-card" style={{ gridColumn: `span ${span}` }}>
      <h3>
        {title}
        <small>{of}</small>
      </h3>
      {children}
    </div>
  )
}
