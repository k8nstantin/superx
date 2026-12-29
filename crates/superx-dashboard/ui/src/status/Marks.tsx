import { Colours } from './Colours'
import { BLUE, GREEN, GREY, YELLOW } from './draw'
import { largest, ranked, type Measured } from './measures'

type Two = { name: string; from: number; to: number; said: string }

/** Two marks joined for each model, against the longest. */
export function Joined({ of, names }: { of: Two[]; names: [string, string] }) {
  const most = Math.max(...of.flatMap((two) => [two.from, two.to]).filter(Number.isFinite), Number.MIN_VALUE)
  const at = (n: number) => (Number.isFinite(n) ? 8 + (n / most) * 380 : 8)
  return (
    <>
      {of.map((two) => (
        <div key={two.name} className="s-row">
          <span className="s-cut">{two.name}</span>
          <svg viewBox="0 0 400 16" width="100%" role="img" aria-label={`${two.name}: ${two.said}`}>
            <line x1={at(two.from)} x2={at(two.to)} y1="8" y2="8" stroke={GREY} strokeWidth="3" />
            <circle cx={at(two.from)} cy="8" r="6" fill={BLUE} />
            <circle cx={at(two.to)} cy="8" r="6" fill={YELLOW} />
          </svg>
          <b>{two.said}</b>
        </div>
      ))}
      <Colours of={[[BLUE, names[0]], [YELLOW, names[1]]]} />
    </>
  )
}

type Ranking = {
  of: Measured[]
  by: (one: Measured) => number
  isMoreBetter: boolean
  said: (n: number) => string
}

/** The models in the order of one measure, the best in green. */
export function Ranked({ of, by, isMoreBetter, said }: Ranking) {
  const all = ranked(of, by, isMoreBetter)
  const most = largest(all, by)
  const without = of.filter((one) => !all.includes(one)).map((one) => one.of.name)
  return (
    <>
      {all.map((one, place) => {
        const colour = place === 0 ? GREEN : one.of.colour
        const end = (by(one) / most) * 185
        return (
          <div key={one.of.name} className="s-row">
            <span className="s-cut">{one.of.name}</span>
            <svg viewBox="0 0 200 14" width="100%" preserveAspectRatio="none" aria-hidden="true">
              <line x1="0" x2={end} y1="7" y2="7" stroke={GREY} strokeWidth="2.5" />
              <circle cx={end + 5} cy="7" r="5.5" fill={colour} />
            </svg>
            <b style={place === 0 ? { color: GREEN } : undefined}>{said(by(one))}</b>
          </div>
        )
      })}
      <span className="s-cap">{isMoreBetter ? 'more is better' : 'less is better'}</span>
      {without.length > 0 && <span className="s-cap">Not captured: {without.join(', ')}</span>}
    </>
  )
}

type Mark = { one: Measured; x: number; y: number }

/** A line of text is this high, and a name about this wide. */
const [HIGH, WIDE] = [13, 90]

/** Where each name stands: beside its mark, or under a name it would cover. */
function apart(marks: Mark[]): (Mark & { name: number })[] {
  const placed: (Mark & { name: number })[] = []
  for (const mark of [...marks].sort((a, b) => a.y - b.y)) {
    const near = placed.filter((other) => Math.abs(other.x - mark.x) < WIDE)
    const lowest = Math.max(...near.map((other) => other.name + HIGH), mark.y)
    placed.push({ ...mark, name: lowest })
  }
  return placed
}

/** Lean against good: to the left fewer tokens for a line, up more that lasts. */
export function Lean({ of }: { of: Measured[] }) {
  const known = of.filter((one) => Number.isFinite(one.for_a_line))
  const longest = largest(known, (one) => one.for_a_line) * 1.25
  const most = largest(known, (one) => one.lasting)
  const marks = apart(known.map((one) => ({ one, x: 60 + (one.for_a_line / longest) * 320, y: 178 - one.still * 160 })))
  return (
    <svg viewBox="0 0 420 210" width="100%" role="img" aria-label="Tokens for a line that stayed, against the share still there">
      <rect x="40" y="8" width="370" height="170" fill="#0c1d66" rx="6" />
      {marks.map(({ one, x, y }) => (
        <circle key={one.of.name} cx={x} cy={y} r={8 + (one.lasting / most) * 13} fill={one.of.colour} fillOpacity="0.9" />
      ))}
      {marks.map(({ one, x, name }) => (
        <text key={one.of.name} x={x + 22} y={name + 4} style={{ fill: '#fff', stroke: '#0c1d66', strokeWidth: 3, paintOrder: 'stroke' }}>
          {one.of.name}
        </text>
      ))}
      <text x="52" y="26">
        LEAN · LASTS
      </text>
      <text x="225" y="200" textAnchor="middle">
        tokens for a line that stayed →
      </text>
      <text x="14" y="95" transform="rotate(-90 14 95)" textAnchor="middle">
        still there →
      </text>
    </svg>
  )
}
