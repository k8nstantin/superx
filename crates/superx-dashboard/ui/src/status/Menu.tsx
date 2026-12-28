import type { Light } from '../generated/Light'
import type { Tone } from '../generated/Tone'

const COLOUR: Record<Tone, string> = {
  good: '#3EE08B',
  look: '#FFC53D',
  bad: '#FF6B7A',
  not_known: '#8E9CCB',
}

type Props = {
  /** How capture and its adapters stand, once that is known. */
  page: { capture: Light; adapters: Light } | null
  /** Whether the page Status is the one that is open. */
  isStatus: boolean
}

/** The menu at the left: the pages that are built, and at its foot how capture stands. */
export function Menu({ page, isStatus }: Props) {
  return (
    <nav className="s-menu" aria-label="Pages">
      <div className="s-name">SuperX</div>
      <a href="/" aria-current={isStatus ? 'page' : undefined}>
        Status
      </a>
      {page && (
        <div className="s-foot">
          <Stand of={page.capture} />
          <Stand of={page.adapters} />
        </div>
      )}
    </nav>
  )
}

function Stand({ of }: { of: Light }) {
  return (
    <span title={of.hover}>
      <i className="s-dot" style={{ background: COLOUR[of.tone] }} />
      {of.said}
    </span>
  )
}
