import { useEffect, useState } from 'react'

export type Tab = { id: string; name: string }

/** Under the bar that stays: a section whose top is above this is the one in view. */
const UNDER_THE_BAR = 160

/** The sections of the page; a click goes to one, and the one in view is marked. */
export function Tabs({ of }: { of: Tab[] }) {
  const [inView, setInView] = useState(of[0]?.id)
  useEffect(() => {
    const look = () => {
      const tops = of.map(({ id }) => ({ id, top: document.getElementById(id)?.getBoundingClientRect().top ?? Infinity }))
      const above = tops.filter(({ top }) => top < UNDER_THE_BAR).sort((a, b) => b.top - a.top)
      setInView(above[0]?.id ?? of[0]?.id)
    }
    look()
    window.addEventListener('scroll', look, { passive: true })
    return () => window.removeEventListener('scroll', look)
  }, [of])
  return (
    <nav className="s-tabs" aria-label="Sections">
      {of.map(({ id, name }) => (
        <a key={id} href={`#${id}`} aria-current={id === inView ? 'true' : undefined}>
          {name}
        </a>
      ))}
    </nav>
  )
}
