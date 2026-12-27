import type { ReactNode } from 'react'
import type { Door } from '../generated/Door'
import { address } from './Opens'

type Props = {
  title: ReactNode
  /** The name of its place on the page, for a door to it. */
  id?: string
  /** What its picture opens, as a link beside the title. */
  more?: Door
  /** Its legend and its switches, in the title's row. */
  right?: ReactNode
  /** On the darker ground of the arena. */
  isDark?: boolean
  children: ReactNode
}

/** A card: its title, its legend, and its picture or table. */
export function Section({ title, id, more, right, isDark, children }: Props) {
  const to = address(more ?? null)
  return (
    <section className={isDark ? 'card dark' : 'card'} id={id}>
      <div className="head">
        <h2>{title}</h2>
        {to !== null && (
          <a className="more" href={to}>
            The numbers ↓
          </a>
        )}
        {right && <div className="right-of">{right}</div>}
      </div>
      {children}
    </section>
  )
}
