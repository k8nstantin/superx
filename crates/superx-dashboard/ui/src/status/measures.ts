import type { Compared } from '../generated/Compared'
import type { Size } from '../size'

/** One model, with its tokens in the size that is chosen and its measures. */
export type Measured = {
  of: Compared
  /** Tokens of it, in the size that is chosen; not a number when it has none. */
  sized: (tokens: number) => number
  /** Lines still there for a million tokens. */
  lasting: number
  /** Lines still there for a turn of the operator. */
  for_a_turn: number
  /** Of the lines that landed, the share still there. */
  still: number
  /** How often the operator broke in, for 100 turns; not a number when its agent does not say. */
  stopped: number
  /** Tokens for a line as it landed, and for a line still there. */
  as_written: number
  after_rework: number
  /** Tokens written for a line still there. */
  for_a_line: number
}

/** The measures of a model there is enough of. */
export function measured(of: Compared, size: Size): Measured {
  const by = size === 'one' ? (of.one ?? NaN) : 1
  const sized = (tokens: number) => tokens * by
  return {
    of,
    sized,
    lasting: (of.kept / sized(of.written)) * 1e6,
    for_a_turn: of.kept / of.turns,
    still: of.kept / of.landed,
    stopped: ((of.stepped_in ?? NaN) * 100) / of.turns,
    as_written: sized(of.landed_tokens) / of.landed,
    after_rework: sized(of.landed_tokens) / of.kept,
    for_a_line: sized(of.written) / of.kept,
  }
}

/** The models by a measure, the best first; one without it is left out. */
export function ranked(all: Measured[], by: (one: Measured) => number, is_more_better: boolean): Measured[] {
  const known = all.filter((one) => Number.isFinite(by(one)))
  return known.sort((a, b) => (is_more_better ? by(b) - by(a) : by(a) - by(b)))
}

/** The largest of a measure, never nothing. */
export function largest(all: Measured[], by: (one: Measured) => number): number {
  return Math.max(...all.map(by).filter(Number.isFinite), Number.MIN_VALUE)
}
