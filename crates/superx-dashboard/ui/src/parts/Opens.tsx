import type { ReactNode } from 'react'
import type { Door } from '../generated/Door'

/**
 * The places that still stand on this page, under the entrance, until the
 * pages Sessions and Long view are built.
 */
const HERE = new Set(['work', 'better', 'models', 'you'])

/** Where a door leads from here: a conversation, a place on this page, or nowhere while its page is not built. */
export function address(door: Door | null): string | null {
  if (door?.kind === 'talk') return `/session/${door.agent}/${door.key}/talk`
  if (door?.kind !== 'page') return null
  const place = door.to.split('#')[1]
  return place !== undefined && HERE.has(place) ? `#${place}` : null
}

type Props = { door: Door | null; className?: string; title?: string; children: ReactNode }

/** Something that a click opens; drawn the same without a link while its door leads nowhere. */
export function Opens({ door, className, title, children }: Props) {
  const to = address(door)
  if (to === null) {
    return (
      <div className={className} title={title}>
        {children}
      </div>
    )
  }
  return (
    <a href={to} className={`${className ?? ''} door`} title={title}>
      {children}
    </a>
  )
}
