import { useMemo } from 'react'
import type { NowRow } from '../generated/NowRow'
import type { Sessions } from '../generated/Sessions'
import { SizeHolder, useSize } from '../size'
import { Menu } from '../status/Menu'
import { Reading } from '../status/Reading'
import { Seg } from '../status/Seg'
import { SessionTable } from '../status/SessionTable'
import '../status/status.css'
import { useInAddress } from '../useInAddress'
import { usePage } from '../usePage'
import { ORDERS, STATES, shown } from './choices'
import './sessions.css'

/** The page of every session: those that run, those that are paused, and those that ended. */
export function SessionsPage() {
  const [range, setRange] = useInAddress('range')
  const asked = range === null ? '/api/sessions' : `/api/sessions?range=${encodeURIComponent(range)}`
  const { page, firstRead, failed } = usePage<Sessions>(asked)
  return (
    <SizeHolder>
      <div className="s-app">
        <Menu page={page} open="sessions" />
        <main className="s-main">
          <Head page={page} />
          {failed !== null && (
            <p className="s-said" role="status">
              {failed} {page && `These numbers are of ${page.as_of}.`}
            </p>
          )}
          {page ? (
            <Every page={page} chosen={range ?? page.range} choose={setRange} />
          ) : (
            firstRead !== null && <Reading far={firstRead} />
          )}
        </main>
      </div>
    </SizeHolder>
  )
}

/** The title, the moment the numbers are of, and the two sizes of a token. */
function Head({ page }: { page: Sessions | null }) {
  const { size, choose } = useSize()
  return (
    <div className="s-top">
      <h1>Sessions</h1>
      {page && (
        <>
          <span className="s-muted">
            {page.said}, as of {page.as_of}
          </span>
          <span className="s-space" />
          <Seg
            name="How tokens are counted"
            of={['As counted', 'In one size']}
            chosen={size === 'one' && page.one_size.is_known ? 1 : 0}
            choose={(place) => choose(place === 1 ? 'one' : 'counted')}
            closed={page.one_size.is_known ? null : 1}
            title={page.one_size.said}
          />
        </>
      )}
    </div>
  )
}

const RANGES: Record<string, string> = { '24h': '24 hours', '7d': '7 days', '30d': '30 days', all: 'All time' }

type EveryProps = { page: Sessions; chosen: string; choose: (range: string) => void }

/** Every session of the range, and the choices of which are shown and in what order. */
function Every({ page, chosen, choose }: EveryProps) {
  const [state, setState] = useInAddress('state')
  const [order, setOrder] = useInAddress('order')
  const [words, setWords] = useInAddress('find')
  const { size } = useSize()
  const rows = useMemo(
    () => shown(page.rows, { state, order, words: words ?? '', size }).map(named),
    [page.rows, state, order, words, size],
  )
  return (
    <section className="s-now">
      <div className="s-head">
        <h2>Every session</h2>
        <span className="s-hint">{counted(page.rows)}</span>
        <span className="s-space" />
        <span className="s-hint">a row opens its conversation, at its newest line</span>
      </div>
      <div className="e-choices">
        <Seg
          name="Range"
          of={page.ranges.map((range) => RANGES[range] ?? range)}
          chosen={page.ranges.findIndex((range) => range === chosen)}
          choose={(place) => choose(page.ranges[place] ?? '')}
        />
        <Seg
          name="Which sessions"
          of={STATES.map((one) => one.said)}
          chosen={Math.max(0, STATES.findIndex((one) => one.name === state))}
          choose={(place) => setState(STATES[place]?.name ?? '')}
        />
        <Seg
          name="Order"
          of={ORDERS.map((one) => one.said)}
          chosen={Math.max(0, ORDERS.findIndex((one) => one.name === order))}
          choose={(place) => setOrder(ORDERS[place]?.name ?? '')}
        />
        <input
          type="search"
          className="e-find"
          placeholder="Search product, branch, model or key"
          aria-label="Search the sessions"
          value={words ?? ''}
          onChange={(event) => setWords(event.target.value)}
        />
      </div>
      {rows.length > 0 ? <SessionTable rows={rows} /> : <p className="s-hint">No session is like that in this range.</p>}
    </section>
  )
}

/** The row with the session's whole name in its hover. */
function named(row: NowRow): NowRow {
  return { ...row, hover: `${row.hover}\n${row.session}` }
}

/** `2 running · 3 paused · 34 ended`. */
function counted(rows: NowRow[]): string {
  const each = STATES.filter((one) => one.name !== '')
  return each.map(({ name, said }) => `${rows.filter((row) => row.state === name).length} ${said.toLowerCase()}`).join(' · ')
}
