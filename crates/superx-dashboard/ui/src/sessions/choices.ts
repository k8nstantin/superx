import type { NowRow } from '../generated/NowRow'
import { figure, type Size } from '../size'

/** Which sessions; the first is every one. */
export const STATES = [
  { name: '', said: 'All' },
  { name: 'running', said: 'Running' },
  { name: 'paused', said: 'Paused' },
  { name: 'ended', said: 'Ended' },
]

/** In what order; the first is the program's own. */
export const ORDERS = [
  { name: '', said: 'Latest first' },
  { name: 'tokens', said: 'Most tokens' },
  { name: 'longest', said: 'Longest' },
]

type Choices = { state: string | null; order: string | null; words: string; size: Size }

/** The rows of that state that hold the words, in that order: those that run first, then those that are paused. */
export function shown(rows: NowRow[], { state, order, words, size }: Choices): NowRow[] {
  const wanted = words.trim().toLowerCase()
  const isShown = (row: NowRow) =>
    (state === null || row.state === state) && (wanted === '' || said(row).includes(wanted))
  const some = rows.filter(isShown)
  if (order !== 'tokens' && order !== 'longest') return some
  const much = (row: NowRow) => (order === 'tokens' ? figure(size, row.written).n : row.time.n)
  const place = (row: NowRow) => STATES.findIndex((one) => one.name === row.state)
  return some.sort((a, b) => place(a) - place(b) || much(b) - much(a))
}

/** What a session can be found by. */
function said(row: NowRow): string {
  return [row.product, row.key, row.under, row.hover, row.model, row.effort, row.session].join('\n').toLowerCase()
}
