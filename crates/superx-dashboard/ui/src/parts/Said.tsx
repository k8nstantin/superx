import type { Twice } from '../generated/Twice'
import { sentence, useSize } from '../size'

/** A sentence with numbers of tokens in it, in the size that is chosen; the other is its hover. */
export function Said({ of }: { of: Twice }) {
  const { size } = useSize()
  const beside = size === 'one' ? of.counted : of.one
  const said = sentence(size, of)
  return <span title={beside !== null && beside !== said ? beside : undefined}>{said}</span>
}
