import type { ReactNode } from 'react'

/** One section of the page: its place for the tabs, its name, and its cards. */
export function Part({ id, name, children }: { id: string; name: string; children: ReactNode }) {
  return (
    <section className="s-part" id={id}>
      <h2>{name}</h2>
      {children}
    </section>
  )
}
