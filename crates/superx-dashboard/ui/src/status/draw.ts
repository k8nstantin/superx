import type { Amount } from '../generated/Amount'
import { figure, type Size } from '../size'

export const GREEN = '#3DDC84'
export const YELLOW = '#FFC83D'
export const RED = '#FF5C5C'
export const BLUE = '#8FB0FF'
export const BLUE_DEEP = '#4C64B4'
export const WHITE = '#F4F7FF'
export const GREY = '#8E9CCB'
export const LINE = '#2C459F'

/** What stands where there is no number. */
export const NONE = '—'

const PALETTE = ['#da3496', '#8a63fe', '#2fafc4', '#D97B2B', BLUE, '#F2A96B', '#D5DDF5', '#6C7FD8']
const NO_PRODUCT = 'No product'

/** The colour of what has none of its own, by its place among the others. */
export function colourAt(place: number, name = ''): string {
  return name === NO_PRODUCT ? GREY : (PALETTE[place % PALETTE.length] ?? BLUE)
}

/** A number, short: `1.2k`, `35k`, `4.1M`. */
export function short(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return NONE
  const size = Math.abs(n)
  if (size >= 1e9) return `${(n / 1e9).toFixed(1)}G`
  if (size >= 1e6) return `${(n / 1e6).toFixed(1)}M`
  if (size >= 1e4) return `${Math.round(n / 1e3)}k`
  if (size >= 1e3) return `${(n / 1e3).toFixed(1)}k`
  return String(Math.round(n * 10) / 10)
}

/** A number with every digit: `12,345`. */
export function whole(n: number): string {
  return n.toLocaleString('en')
}

/** A share of 1 as a whole percentage. */
export function percent(share: number | null): string {
  return share === null ? NONE : `${Math.round(share * 100)}%`
}

/** `a` for each `b`; none of nothing. */
export function each(a: number, b: number): number | null {
  return b > 0 ? a / b : null
}

/** A number with some digits behind the point. */
export function fixed(n: number | null, digits = 1): string {
  return n === null || !Number.isFinite(n) ? NONE : n.toFixed(digits)
}

/** An amount of tokens in the size that is chosen. */
export function tokens(size: Size, of: Amount | null): string {
  return of === null ? NONE : figure(size, of).short
}

/** A time, short: `54 s`, `12 min`, `3.4 h`. */
export function spell(secs: number | null): string {
  if (secs === null) return NONE
  if (secs < 90) return `${Math.round(secs)} s`
  if (secs < 5400) return `${Math.round(secs / 60)} min`
  return `${(secs / 3600).toFixed(1)} h`
}
