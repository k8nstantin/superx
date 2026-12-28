/** A green light that pulses: it runs. */
export function Live({ size }: { size: number }) {
  return (
    <svg className="s-sign" width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
      <circle className="s-pulse" cx="8" cy="8" r="5" fill="none" stroke="#3EE08B" strokeWidth="1.5" />
      <circle cx="8" cy="8" r="4.2" fill="#3EE08B" />
    </svg>
  )
}

/** Two yellow bars: it is paused. */
export function Paused() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
      <path d="M5.5 4v8M10.5 4v8" stroke="#FFC53D" strokeWidth="3" strokeLinecap="round" />
    </svg>
  )
}

/** A red dot: it has ended. */
export function Ended() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="4.2" fill="#FF5C5C" />
    </svg>
  )
}
