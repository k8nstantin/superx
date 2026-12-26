import type { Amount } from '../generated/Amount'

/** A number as it is shown, the whole one in its hover. */
export function Num({ of }: { of: Amount }) {
  return <span title={of.whole}>{of.short}</span>
}
