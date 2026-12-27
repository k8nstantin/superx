import type { Card } from '../generated/Card'
import { around } from '../charts/shapes'
import { Square } from '../parts/Legend'
import { Num } from '../parts/Num'
import { Opens } from '../parts/Opens'

const STATES = { running: 'Running', paused: 'Paused', ended: 'Ended' }
/** The ring of the context. */
const RING = 34
/** The bar of what was written, and the gap between its two parts. */
const SPLIT = 96
const GAP = 2
/** The bars of the replies: the step from one to the next, and how tall the tallest is. */
const STEP = 8
const TALL = 34

/** One session that runs or is paused: a click opens its conversation. */
export function Tile({ card }: { card: Card }) {
  const effort = card.effort?.replace(' effort', '')
  return (
    <Opens door={card.opens} className="session" title={`${card.session}\n${card.hover}`}>
      <div className="session-top">
        <Dot state={card.state} />
        <span className="product">{card.product}</span>
        {card.key !== null && <span className="muted">{card.key}</span>}
        <span className="mind">
          <Square colour={card.colour} />
          {card.model}
          {effort && ` · ${effort}`}
        </span>
      </div>
      <div className="session-mid">
        <Ring card={card} />
        <div className="session-written">
          <span>
            <b className="huge">
              <Num of={card.written} />
            </b>
            <span className="muted">written</span>
          </span>
          <span className="muted thinking">
            {card.thinking_at !== null && <Split thinking={card.thinking_at} said={card.thinking} />}
            {card.thinking}
          </span>
        </div>
        <div className="session-time">
          <b title={card.time.whole}>{card.time.short}</b>
          <span className="muted" title={card.replies}>
            {card.ago}
          </span>
        </div>
      </div>
      <Replies card={card} />
    </Opens>
  )
}

/** The sign of a session: round, green and pulsing while it runs; two bars, yellow, while it is paused. */
function Dot({ state }: { state: Card['state'] }) {
  return (
    <svg className="sign" width="16" height="16" viewBox="0 0 16 16" role="img" aria-label={STATES[state]}>
      <title>{STATES[state]}</title>
      {state === 'running' ? (
        <>
          <circle className="pulse" cx="8" cy="8" r="4" fill="#3DDC84" />
          <circle cx="8" cy="8" r="4" fill="#3DDC84" />
        </>
      ) : (
        <path d="M5.5 4v8M10.5 4v8" stroke="#FFC83D" strokeWidth="3" strokeLinecap="round" />
      )}
    </svg>
  )
}

/** The context as a ring, a share of what the model takes. */
function Ring({ card }: { card: Card }) {
  const all = around(RING)
  return (
    <svg className="ring" width="84" height="84" viewBox="0 0 88 88" role="img" aria-label={`Context ${card.context_said}`}>
      <title>{`Context ${card.context_said}`}</title>
      <circle cx="44" cy="44" r={RING} fill="none" stroke="#263E98" strokeWidth="9" />
      {card.context !== null && (
        <circle
          cx="44"
          cy="44"
          r={RING}
          fill="none"
          stroke={card.colour}
          strokeWidth="9"
          strokeLinecap="round"
          strokeDasharray={`${Math.min(card.context, 1) * all} ${all}`}
          transform="rotate(-90 44 44)"
        />
      )}
      <text x="44" y="47" textAnchor="middle" className={card.context === null ? 'ring-none' : 'ring-said'}>
        {card.context_said}
      </text>
      <text x="44" y="61" textAnchor="middle" className="ring-name">
        context
      </text>
    </svg>
  )
}

/** What was written as one bar: text and code, then thinking. */
function Split({ thinking, said }: { thinking: number; said: string }) {
  const at = SPLIT * (1 - thinking)
  return (
    <svg width={SPLIT} height="8" viewBox={`0 0 ${SPLIT} 8`} role="img" aria-label={said}>
      {at > GAP && <rect x="0" y="0" width={at - GAP / 2} height="8" rx="3" fill="#8FB0FF" />}
      {SPLIT - at > GAP && <rect x={at + GAP / 2} y="0" width={SPLIT - at - GAP / 2} height="8" rx="3" fill="#5B82F0" />}
    </svg>
  )
}

/** Its replies in each five minutes of the last two hours, the newest the brightest. */
function Replies({ card }: { card: Card }) {
  const { bars } = card
  const top = Math.max(...bars.map((bar) => bar.n ?? 0), 1)
  return (
    <svg
      className="replies"
      viewBox={`0 0 ${bars.length * STEP} ${TALL + 2}`}
      preserveAspectRatio="none"
      role="img"
      aria-label="Replies in each five minutes of the last two hours"
    >
      {bars.map((bar, place) => {
        const tall = Math.max(((bar.n ?? 0) / top) * TALL, 1.5)
        return (
          <rect
            key={place}
            x={place * STEP}
            y={TALL + 2 - tall}
            width={STEP - 2}
            height={tall}
            fill={bar.n ? card.colour : '#263E98'}
            fillOpacity={0.55 + (0.45 * place) / Math.max(bars.length - 1, 1)}
          >
            <title>{`${bar.when}: ${bar.said}`}</title>
          </rect>
        )
      })}
    </svg>
  )
}
