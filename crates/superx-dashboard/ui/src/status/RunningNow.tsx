import type { Now } from '../generated/Now'
import { SessionTable } from './SessionTable'
import { Live } from './Signs'

/** The sessions that run or are paused, and under them those that ended. */
export function RunningNow({ now }: { now: Now }) {
  return (
    <section className="s-now" id="running">
      <div className="s-head">
        <h2>Running now</h2>
        <span className="s-live">
          <Live size={10} /> LIVE
        </span>
        <span className="s-space" />
        <span className="s-hint">a row opens its conversation, at its newest line</span>
      </div>
      <SessionTable rows={now.rows} />
      <div className="s-under">
        <span className="s-hint">{now.ended.length} ended today</span>
        {now.ended.map((one) => (
          <a key={one.session} className="s-gone" href={one.opens}>
            <b>{one.product}</b> {one.line}
          </a>
        ))}
        <span className="s-space" />
        <a className="s-all" href="/sessions">
          All sessions ›
        </a>
      </div>
    </section>
  )
}
