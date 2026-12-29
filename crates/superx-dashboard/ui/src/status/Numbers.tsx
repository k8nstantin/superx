import type { Number as One } from '../generated/Number'
import { figure, useSize } from '../size'

/** The strip has a bar for each hour of a day; a longer range is drawn to it. */
const BARS = 24

/** Six numbers under the warnings. */
export function Numbers({ of }: { of: One[] }) {
  const { size } = useSize()
  return (
    <div className="s-numbers">
      {of.map((one) => (
        <div key={one.name} className="s-number">
          <div className="s-number-name">{one.name}</div>
          <div className="s-number-word" title={one.tokens?.whole}>
            {one.tokens ? figure(size, one.tokens).short : one.word}
          </div>
          <div className="s-cap">{one.strip ? <Strip lit={one.strip[0]} of={one.strip[1]} /> : one.line}</div>
        </div>
      ))}
    </div>
  )
}

function Strip({ lit, of }: { lit: number; of: number }) {
  const bars = Math.min(of, BARS)
  const on = of <= BARS ? lit : Math.round((lit * BARS) / of)
  return (
    <span className="s-strip" role="img" aria-label={`${lit} of ${of} hours`}>
      {Array.from({ length: bars }, (_, at) => (
        <i key={at} className={at < on ? 's-lit' : undefined} />
      ))}
    </span>
  )
}
