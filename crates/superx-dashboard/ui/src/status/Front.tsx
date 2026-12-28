import type { ReactNode } from 'react'
import type { Today } from '../generated/Today'
import type { Weeks } from '../generated/Weeks'
import { ArenaSection } from '../today/ArenaSection'
import { FlowSection } from '../today/FlowSection'
import { YouSection } from '../today/YouSection'
import { Judged } from './Judged'
import { Worth } from './Worth'

/** The pictures of the front: the models, the worth, the operator, and where the tokens went. */
export function Front({ today, worth }: { today: Today | null; worth: Weeks }) {
  return (
    <>
      <div className="s-place" id="models">
        {today ? (
          <>
            <ArenaSection arena={today.arena} />
            <Judged quality={today.quality} />
          </>
        ) : (
          <Coming>Which model, which effort · 30 days</Coming>
        )}
      </div>
      <div className="s-pair">
        <Worth worth={worth} />
        <div className="s-place" id="you">
          {today ? <YouSection you={today.you} isAlone /> : <Coming>You · today against your usual day</Coming>}
        </div>
      </div>
      <div className="s-place" id="tokens">
        {today ? <FlowSection flow={today.flow} isAlone /> : <Coming>Where the tokens went · 7 days</Coming>}
      </div>
    </>
  )
}

/** A picture whose numbers are still counted. */
function Coming({ children }: { children: ReactNode }) {
  return (
    <section className="s-now s-reading" role="status">
      <h2>{children}</h2>
      <span className="s-cap">being counted</span>
    </section>
  )
}
