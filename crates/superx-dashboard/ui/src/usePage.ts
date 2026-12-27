import { useEffect, useState } from 'react'

/** What is known of a page: its last answer, and what became of the last try. */
export type Known<T> = {
  page: T | null
  /** How far the first read is, of 1, while it goes on. */
  firstRead: number | null
  /** Why the last try gave nothing. */
  failed: string | null
}

/** How soon it asks again while it has no answer that says so. */
const WITHOUT_ANSWER_SECS = 2
/** The program's own limit for an answer is 30 s. */
const PATIENCE_MS = 40_000

/** The page at `address`, asked for again as often as it says while it is in front. */
export function usePage<T extends { page_secs: number }>(address: string): Known<T> {
  const [known, setKnown] = useState<Known<T>>({ page: null, firstRead: null, failed: null })
  useEffect(() => {
    const over = new AbortController()
    let timer: number | undefined
    let isAsking = false
    const ask = async () => {
      window.clearTimeout(timer)
      if (isAsking || document.hidden) return
      isAsking = true
      const said = await once<T>(address, over.signal)
      isAsking = false
      if (over.signal.aborted) return
      setKnown((before) => ({ ...said, page: said.page ?? before.page }))
      timer = window.setTimeout(ask, (said.page?.page_secs ?? WITHOUT_ANSWER_SECS) * 1000)
    }
    void ask()
    document.addEventListener('visibilitychange', ask)
    return () => {
      over.abort()
      window.clearTimeout(timer)
      document.removeEventListener('visibilitychange', ask)
    }
  }, [address])
  return known
}

async function once<T>(address: string, over: AbortSignal): Promise<Known<T>> {
  const none = { page: null, firstRead: null, failed: null }
  try {
    const answer = await fetch(address, { signal: AbortSignal.any([over, AbortSignal.timeout(PATIENCE_MS)]) })
    const said = await answer.json()
    if (answer.ok) return { ...none, page: said as T }
    if (typeof said.first_read === 'number') return { ...none, firstRead: said.first_read }
    return { ...none, failed: String(said.error ?? answer.status) }
  } catch {
    return { ...none, failed: 'The program does not answer.' }
  }
}
