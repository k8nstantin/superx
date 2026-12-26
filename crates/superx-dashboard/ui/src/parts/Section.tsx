import type { ReactNode } from 'react'

/** A card: its title, one line that says what it shows, and what is in it. */
export function Section({ title, line, children }: { title: string; line?: string; children: ReactNode }) {
  return (
    <section className="card">
      <div className="head">
        <h2>{title}</h2>
        {line && <p className="lead">{line}</p>}
      </div>
      {children}
    </section>
  )
}
