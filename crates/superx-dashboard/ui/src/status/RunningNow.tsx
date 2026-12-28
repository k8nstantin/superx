import type { Now } from '../generated/Now'
import { NowRow } from './NowRow'
import { Live } from './Signs'

/** Its columns: the name, the width, and whether it stands at the right. */
const COLUMNS: { name: string; width: number; right?: boolean }[] = [
  { name: '', width: 24 },
  { name: 'Session', width: 186 },
  { name: 'Model', width: 116 },
  { name: 'Doing', width: 92 },
  { name: 'Context', width: 96 },
  { name: 'Files now', width: 142 },
  { name: 'Shipped', width: 156 },
  { name: 'Circling', width: 74, right: true },
  { name: 'Msgs', width: 50, right: true },
  { name: 'Lines +/−', width: 76, right: true },
  { name: 'Written', width: 112 },
  { name: 'Working', width: 70, right: true },
  { name: 'Fails', width: 46, right: true },
  { name: 'Idle', width: 44, right: true },
  { name: '', width: 16 },
]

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
      <table className="s-table">
        <thead>
          <tr>
            {COLUMNS.map((column, place) => (
              <th key={place} className={column.right ? 'r' : undefined} style={{ width: column.width }}>
                {column.name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {now.rows.map((row) => (
            <NowRow key={row.session} row={row} />
          ))}
        </tbody>
      </table>
      <div className="s-under">
        <span className="s-hint">{now.ended.length} ended today</span>
        {now.ended.map((one) => (
          <a key={one.session} className="s-gone" href={one.opens}>
            <b>{one.product}</b> {one.line}
          </a>
        ))}
        <span className="s-space" />
        <a className="s-all" href={now.all}>
          All sessions ›
        </a>
      </div>
    </section>
  )
}
