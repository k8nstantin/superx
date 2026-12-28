import { BLUE, short } from './draw'

export type Row = { name: string; whole?: string; n: number; colour?: string; said?: string }

/** Bars that lie, one for each thing, against the longest. */
export function Rows({ of }: { of: Row[] }) {
  const most = Math.max(...of.map((row) => row.n), 1)
  if (of.length === 0) return <span className="s-cap">None.</span>
  return of.map((row) => (
    <div key={row.whole ?? row.name} className="s-row" title={`${row.whole ?? row.name}: ${row.said ?? row.n.toLocaleString('en')}`}>
      <span className="s-cut">{row.name}</span>
      <span className="s-lane">
        <i style={{ width: `${(row.n / most) * 100}%`, background: row.colour ?? BLUE, borderRadius: 3 }} />
      </span>
      <b>{row.said ?? short(row.n)}</b>
    </div>
  ))
}
