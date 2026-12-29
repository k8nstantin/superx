import { useCallback, useEffect, useState } from 'react'
import type { Found } from '../generated/Found'

/** So long after the last key the words are looked for. */
const AFTER_KEY_MS = 350

export type Finding = {
  found: Found | null
  isLooking: boolean
  failed: string | null
  /** Looks on in the lines before those looked through. */
  on: () => void
}

/** The lines of `session` that hold `words`, the newest first; nothing without words. */
export function useFind(session: string, words: string, isEverything: boolean): Finding {
  const [found, setFound] = useState<Found | null>(null)
  const [isLooking, setLooking] = useState(false)
  const [failed, setFailed] = useState<string | null>(null)

  const look = useCallback(
    async (before: Found | null, over: AbortSignal) => {
      const query = new URLSearchParams({ q: words, session })
      if (isEverything) query.set('everything', '1')
      if (before?.next) query.set('before', before.next)
      setLooking(true)
      try {
        const given = await fetch(`/api/find?${query}`, { signal: over })
        const said = await given.json()
        if (over.aborted) return
        if (!given.ok) return setFailed(String(said.error ?? given.status))
        const more = said as Found
        setFailed(null)
        setFound({ ...more, hits: [...(before?.hits ?? []), ...more.hits], looked: (before?.looked ?? 0) + more.looked })
      } catch {
        if (!over.aborted) setFailed('The program does not answer.')
      } finally {
        if (!over.aborted) setLooking(false)
      }
    },
    [session, words, isEverything],
  )

  const [round, setRound] = useState<AbortController | null>(null)
  useEffect(() => {
    setFound(null)
    setFailed(null)
    setLooking(false)
    if (words === '') return
    const over = new AbortController()
    setRound(over)
    const timer = window.setTimeout(() => void look(null, over.signal), AFTER_KEY_MS)
    return () => {
      over.abort()
      window.clearTimeout(timer)
    }
  }, [look, words])

  const on = () => {
    if (round && !isLooking) void look(found, round.signal)
  }
  return { found, isLooking, failed, on }
}
