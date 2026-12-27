import type { Ended as One } from '../generated/Ended'
import { StateDot } from '../parts/Sign'

/** The sessions that ended in the last day, until the page Sessions holds them. */
export function Ended({ ended }: { ended: One[] }) {
  if (ended.length === 0) return null
  return (
    <div className="gone">
      <span className="small">Ended in the last 24 hours</span>
      {ended.map((one) => (
        <span key={one.session} title={one.session}>
          <StateDot state="ended" word={one.product} />
          <span className="small">{one.line}</span>
        </span>
      ))}
    </div>
  )
}
