import type { Light } from '../generated/Light'
import type { Tone } from '../generated/Tone'

const COLOUR: Record<Tone, string> = {
  good: '#3EE08B',
  look: '#FFC53D',
  bad: '#FF6B7A',
  not_known: '#8E9CCB',
}

type Props = {
  /** How capture and its adapters stand and how many sessions run, once that is known. */
  page: { capture: Light; adapters: Light; running: number } | null
  /** The one that is open. */
  open: 'status' | 'sessions'
}

/** The menu at the left: the pages that are built, and at its foot how capture stands. */
export function Menu({ page, open }: Props) {
  return (
    <nav className="s-menu" aria-label="Pages">
      <div className="s-name">SuperX</div>
      <a href="/" aria-current={open === 'status' ? 'page' : undefined}>
        Status
      </a>
      <a href="/sessions" aria-current={open === 'sessions' ? 'page' : undefined}>
        Sessions {page && page.running > 0 && <span className="s-run">{page.running} running</span>}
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
