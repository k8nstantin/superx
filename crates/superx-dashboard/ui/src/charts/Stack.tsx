import type { Part } from '../generated/Part'

type Props = {
  parts: Part[]
  /** The length that fills the whole track. */
  of: number
  width: number
  height: number
  /** What is said before the parts. */
  whole: string
}

/** One bar of parts beside each other, on a track; all of it said at once. */
export function Stack({ parts, of, width, height, whole }: Props) {
  const drawn = parts.filter((part) => part.n > 0)
  return (
    <span className="tip" tabIndex={0} aria-label={[whole, ...drawn.map((part) => part.hover)].join(', ')}>
      <span className="track" style={{ width, height }}>
        {drawn.map((part) => (
          <span key={part.hover} style={{ width: `${(part.n / of) * 100}%`, background: part.colour }} />
        ))}
      </span>
      <span className="words" aria-hidden="true">
        {[whole, ...drawn.map((part) => part.hover)].join('\n')}
      </span>
    </span>
  )
}
