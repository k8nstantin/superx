import type { ReactNode } from 'react'
import type { Doing } from '../generated/Doing'
import type { NowRow as Row } from '../generated/NowRow'
import type { State } from '../generated/State'
import { Num } from '../parts/Num'
import { Ended, Live, Paused } from './Signs'

const COLOUR: Record<Doing, string> = {
  verifying: '#3D63DB',
  reading: '#1E5E8A',
  writing: '#11806A',
  working: '#4757C9',
  thinking: '#7A4FD0',
  quiet: '#27408F',
}

const NOTHING = '—'

const STATES: Record<State, { said: string; sign: ReactNode }> = {
  running: { said: 'It runs', sign: <Live size={14} /> },
  paused: { said: 'It is paused', sign: <Paused /> },
  ended: { said: 'It has ended', sign: <Ended /> },
}

/** One session; a click anywhere on it opens its conversation. */
export function NowRow({ row }: { row: Row }) {
  return (
    <tr onClick={() => window.location.assign(row.opens)}>
      <td title={STATES[row.state].said}>{STATES[row.state].sign}</td>
      <td title={row.hover}>
        <a className="s-session" href={row.opens} onClick={(click) => click.stopPropagation()}>
          <div className="s-product">
            {row.product} {row.key !== null && <span className="s-key">{row.key}</span>}
          </div>
          <span className="s-mono">{row.under}</span>
        </a>
      </td>
      <td>
        <div className="s-line">
          <span className="s-square" style={{ background: row.colour }} />
          <span className="s-strong">{row.model}</span>
        </div>
        <div className="s-effort">{row.effort}</div>
      </td>
      <td>
        <span className="s-doing" style={{ background: COLOUR[row.doing] }}>
          {row.doing}
        </span>
      </td>
      <td>
        <div className="s-line">
          <Track at={row.context} colour={row.colour} />
          <span className="s-strong">{row.context_said}</span>
        </div>
      </td>
      <td title={row.files.map((file) => file.path).join('\n')}>
        <span className="s-mono">{row.files.map((file) => file.name).join(' · ') || NOTHING}</span>
      </td>
      <td>
        <Shipped row={row} />
      </td>
      <td className="r" title={row.circling_said}>
        {row.circling}
      </td>
      <td className="r">{row.messages}</td>
      <td className="r">
        <span className="s-in">+{row.added}</span> <span className="s-out">−{row.removed}</span>
      </td>
      <td>
        <div className="s-written">
          <Num of={row.written} />
        </div>
        <div className="s-think">
          <Track at={row.thinking_at} />
          <span>{row.thinking}</span>
        </div>
      </td>
      <td className="r">
        <Num of={row.time} />
      </td>
      <td className="r">
        <span className={row.fails > 0 ? 's-out' : undefined}>{row.fails}</span>
      </td>
      <td className="r">{row.idle}</td>
      <td>
        <span className="s-open">›</span>
      </td>
    </tr>
  )
}

/** A bar filled as far as `at`, of 1. */
function Track({ at, colour }: { at: number | null; colour?: string }) {
  const width = `${Math.min(at ?? 0, 1) * 100}%`
  return (
    <span className="s-track">
      <span style={{ width, background: colour }} />
    </span>
  )
}

/** That it waits for the operator, else the newest thing it shipped. */
function Shipped({ row }: { row: Row }) {
  if (row.waits) return <b className="s-shipped s-waits">waiting for you</b>
  if (row.shipped === null) return <span className="s-shipped">{NOTHING}</span>
  return (
    <span className="s-shipped" title={`${row.shipped.what}, ${row.shipped.ago} ago`}>
      {row.shipped.what} <span className="s-muted">· {row.shipped.ago}</span>
    </span>
  )
}
