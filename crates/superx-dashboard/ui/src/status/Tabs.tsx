import { useEffect, useRef, useState } from 'react'

export type Tab = { id: string; name: string }

/** How far under the bar that stays a section comes to stand when its tab is clicked. */
const APART = 27
/** A section whose top is no further than this under the bar is the one in view. */
const IN_VIEW = 77

/** The sections of the page; a click goes to one, and the one in view is marked. */
export function Tabs({ of }: { of: Tab[] }) {
  const [inView, setInView] = useState(of[0]?.id)
  const nav = useRef<HTMLElement>(null)
  useEffect(() => {
    const bar = nav.current?.parentElement
    if (!bar) return
    // The tabs take one row or more, as the window is wide: the style sheet is told how far down the bar reaches.
    const measure = () => document.documentElement.style.setProperty('--under-bar', `${bar.offsetHeight + APART}px`)
    measure()
    const watch = new ResizeObserver(measure)
    watch.observe(bar)
    return () => watch.disconnect()
  }, [])
  useEffect(() => {
    const look = () => {
      const under = (nav.current?.parentElement?.offsetHeight ?? 0) + IN_VIEW
      const tops = of.map(({ id }) => ({ id, top: document.getElementById(id)?.getBoundingClientRect().top ?? Infinity }))
      const above = tops.filter(({ top }) => top < under).sort((a, b) => b.top - a.top)
      setInView(above[0]?.id ?? of[0]?.id)
    }
    look()
    window.addEventListener('scroll', look, { passive: true })
    return () => window.removeEventListener('scroll', look)
  }, [of])
  return (
    <nav className="s-tabs" ref={nav} aria-label="Sections">
      {of.map(({ id, name }) => (
        <a key={id} href={`#${id}`} aria-current={id === inView ? 'true' : undefined}>
          {name}
        </a>
      ))}
    </nav>
  )
}
