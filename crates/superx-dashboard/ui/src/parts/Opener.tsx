import type { ReactNode } from 'react'

/** A name whose row opens to what is under it. */
export function Opener({ isOpen, toggle, children }: { isOpen: boolean; toggle: () => void; children: ReactNode }) {
  return (
    <button type="button" className="opener" aria-expanded={isOpen} onClick={toggle}>
      <span className="muted" aria-hidden="true">
        {isOpen ? '▾' : '▸'}
      </span>
      <span>{children}</span>
    </button>
  )
}
