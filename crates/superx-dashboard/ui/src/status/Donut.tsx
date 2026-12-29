import { short } from './draw'

const AROUND = 389.6

export type Slice = { name: string; n: number; colour: string }

/** Shares of a whole as a ring, with the whole in its middle and the names beside it. */
export function Donut({ of, middle }: { of: Slice[]; middle: string }) {
  const all = of.reduce((sum, slice) => sum + slice.n, 0)
  const share = (n: number) => Math.round((n * 100) / Math.max(all, 1))
  let far = 0
  return (
    <div className="s-donut">
      <svg viewBox="0 0 180 180" width="170" role="img" aria-label={of.map((slice) => `${slice.name} ${share(slice.n)}%`).join(', ')}>
        {of.map((slice) => {
          const long = (slice.n / Math.max(all, 1)) * AROUND
          const from = far
          far += long
          return (
            <circle
              key={slice.name}
              cx="90"
              cy="90"
              r="62"
              fill="none"
              stroke={slice.colour}
              strokeWidth="24"
              strokeDasharray={`${Math.max(long - 2, 0.6)} ${AROUND}`}
              strokeDashoffset={-from}
              transform="rotate(-90 90 90)"
            >
              <title>{`${slice.name}: ${short(slice.n)}, ${share(slice.n)}%`}</title>
            </circle>
          )
        })}
        <text className="s-middle" x="90" y="95" textAnchor="middle">
          {middle}
        </text>
      </svg>
      <div className="s-names">
        {of.map((slice) => (
          <div key={slice.name} className="s-row s-two">
            <span className="s-cut">
              <i className="s-key-dot" style={{ background: slice.colour }} />
              {slice.name}
            </span>
            <b>{share(slice.n) || 'under 1'}%</b>
          </div>
        ))}
      </div>
    </div>
  )
}
