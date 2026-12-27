import type { ReactNode } from 'react'
import type { Kind } from '../generated/Kind'

/** What each colour stands for; nothing for a single one. */
export function Legend({ kinds }: { kinds: Kind[] }) {
  if (kinds.length < 2) return null
  return (
    <div className="legend">
      <Kinds kinds={kinds} />
    </div>
  )
}

/** Each colour beside its name, for a legend that holds other marks too. */
export function Kinds({ kinds }: { kinds: Kind[] }) {
  return kinds.map((kind) => (
    <span key={kind.name}>
      <Square colour={kind.colour} />
      {kind.name}
    </span>
  ))
}

/** A colour beside the name it stands for. */
export function Square({ colour }: { colour: string }) {
  return <span className="square" style={{ background: colour }} />
}

/** A small drawing beside what it stands for. */
export function Drawn({ word, children }: { word: string; children: ReactNode }) {
  return (
    <span>
      {children}
      {word}
    </span>
  )
}
