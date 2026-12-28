import type { ReactNode } from 'react'

/** A name, its number, and a line under it. */
export type Key = [name: string, said: ReactNode, line?: ReactNode]

/** Numbers side by side, each under its name. */
export function Keys({ of }: { of: Key[] }) {
  return (
    <div className="s-keys">
      {of.map(([name, said, line]) => (
        <div key={name}>
          <span className="s-cap">{name}</span>
          <b>{said}</b>
          {line !== undefined && line !== '' && <span className="s-cap">{line}</span>}
        </div>
      ))}
    </div>
  )
}
