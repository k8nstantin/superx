import type { Kind } from '../generated/Kind'

/** What each colour stands for; nothing for a single one. */
export function Legend({ kinds }: { kinds: Kind[] }) {
  if (kinds.length < 2) return null
  return (
    <div className="legend">
      {kinds.map((kind) => (
        <span key={kind.name}>
          <Square colour={kind.colour} />
          {kind.name}
        </span>
      ))}
    </div>
  )
}

/** A colour beside the name it stands for. */
export function Square({ colour }: { colour: string }) {
  return <span className="square" style={{ background: colour }} />
}
