import { NONE, WHITE } from './draw'

/** A stretch of the dial's bow: up to which part of 1, and its colour. */
export type Bow = [to: number, colour: string]

type Props = { name: string; share: number | null; bows: Bow[]; line: string; of: string }

const at = (part: number, far: number): string => {
  const angle = Math.PI * (1 - part)
  return `${80 + far * Math.cos(angle)} ${78 - far * Math.sin(angle)}`
}

/** A dial: where a share stands between wrong and right. */
export function Dial({ name, share, bows, line, of }: Props) {
  const said = share === null ? NONE : `${Math.round(share * 100)}%`
  const starts = [0, ...bows.map(([to]) => to)]
  const [x2, y2] = at(share ?? 0, 48).split(' ')
  return (
    <div className="s-card s-dial" style={{ gridColumn: 'span 2' }}>
      <span className="s-cap">{name}</span>
      <svg viewBox="0 0 160 92" width="100%" role="img" aria-label={`${name}: ${said}`}>
        {bows.map(([to, colour], place) => (
          <path
            key={place}
            d={`M${at((starts[place] ?? 0) + 0.006, 62)}A62 62 0 0 1 ${at(to - 0.006, 62)}`}
            fill="none"
            stroke={colour}
            strokeWidth="10"
          />
        ))}
        {share !== null && <line x1="80" y1="78" x2={x2} y2={y2} stroke={WHITE} strokeWidth="3.5" strokeLinecap="round" />}
        <circle cx="80" cy="78" r="5" fill={WHITE} />
      </svg>
      <span className="s-num">{said}</span>
      <span className="s-cap">{line}</span>
      <span className="s-cap s-faint">{of}</span>
    </div>
  )
}
