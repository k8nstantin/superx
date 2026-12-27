import type { Amount } from '../generated/Amount'
import { figure, other, useSize } from '../size'

/** A number as it is shown; its hover has every digit, and for tokens the same in the other size. */
export function Num({ of }: { of: Amount }) {
  const { size } = useSize()
  const beside = other(size, of)
  const whole = figure(size, of).whole
  return <span title={beside ? `${whole} · ${beside.whole}` : whole}>{figure(size, of).short}</span>
}
