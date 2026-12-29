import { useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'

/** One thing that is drawn, and what is said of it. */
export type Mark = {
  /** Its outline. */
  d: string
  /** A larger outline that catches the pointer, for a thin one. */
  hit?: string
  fill: string
  opacity?: number
  hover: string
  /** Where its words stand. */
  x: number
  y: number
  /** The address a click on it opens, where it has its own. */
  opens?: string | null
  /** Whether light stands around it. */
  glows?: boolean
}

type Props = {
  label: string
  width: number
  height: number
  marks: Mark[]
  minWidth?: number
  /** The address a click on the drawing opens. */
  opens?: string | null
  /** What is drawn under the marks. */
  under?: ReactNode
  /** What is drawn over the marks: lines and names. */
  children?: ReactNode
}

/** The mark that is looked at, and where its words stand, as shares of the drawing. */
type Looked = { place: number; left: number; top: number }

/** Words of a mark this near the top stand under it. */
const NEAR_TOP = 0.35

/**
 * A drawing whose marks say what they are, to the pointer and, one after the
 * other with the arrow keys, to the keyboard.
 */
export function Chart({ label, width, height, marks, minWidth, opens, under, children }: Props) {
  const [looked, setLooked] = useState<Looked | null>(null)
  const mark = looked === null ? undefined : marks[looked.place]
  const onKeyDown = (event: KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key]
    if (step === undefined || marks.length === 0) return
    event.preventDefault()
    const before = looked?.place ?? (step > 0 ? -1 : marks.length)
    const place = Math.min(Math.max(before + step, 0), marks.length - 1)
    const next = marks[place]
    if (next) setLooked({ place, left: next.x / width, top: next.y / height })
  }
  const onPointer = (place: number) => (event: PointerEvent<SVGPathElement>) => {
    const box = event.currentTarget.ownerSVGElement?.getBoundingClientRect()
    if (!box) return
    setLooked({ place, left: (event.clientX - box.left) / box.width, top: (event.clientY - box.top) / box.height })
  }
  const go = (to: string | null | undefined) => {
    if (to) window.location.assign(to)
  }
  const onEnter = (event: KeyboardEvent) => {
    if (event.key === 'Enter') go(mark?.opens ?? opens)
    else onKeyDown(event)
  }
  return (
    <div
      className={opens ? 'chart opens' : 'chart'}
      style={{ minWidth }}
      role="group"
      aria-label={`${label}. The arrow keys go through it.`}
      tabIndex={0}
      onKeyDown={onEnter}
      onClick={() => go(mark?.opens ?? opens)}
      onBlur={() => setLooked(null)}
      onPointerLeave={() => setLooked(null)}
    >
      <svg viewBox={`0 0 ${width} ${height}`} aria-hidden="true">
        {under}
        {marks.map((one, place) => (
          <path
            key={place}
            d={one.d}
            fill={one.fill}
            fillOpacity={place === looked?.place ? 1 : one.opacity}
            className={one.glows ? 'glows' : undefined}
          />
        ))}
        {children}
        {marks.map((one, place) => (
          <path
            key={place}
            d={one.hit ?? one.d}
            fill="transparent"
            className={one.opens ? 'opens' : undefined}
            onPointerMove={onPointer(place)}
          />
        ))}
      </svg>
      {mark && looked && <Words said={mark.hover} at={looked} />}
    </div>
  )
}

/** The words of a mark, kept inside the drawing at its sides. */
function Words({ said, at }: { said: string; at: Looked }) {
  const [left, top] = [at.left * 100, at.top * 100]
  const down = at.top < NEAR_TOP ? '20px' : 'calc(-100% - 10px)'
  return (
    <div className="words" aria-live="polite" style={{ left: `${left}%`, top: `${top}%`, transform: `translate(${-left}%, ${down})` }}>
      {said}
    </div>
  )
}
