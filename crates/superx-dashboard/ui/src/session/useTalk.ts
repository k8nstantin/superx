import { useCallback, useEffect, useRef, useState } from 'react'
import type { Talk } from '../generated/Talk'
import type { TalkLine } from '../generated/TalkLine'
import type { TalkWho } from '../generated/TalkWho'

/** The most lines the page keeps: those nearest the view. */
const KEEPS = 2000
/** The program's own limit for an answer is 30 s. */
const PATIENCE_MS = 40_000

/** Which lines are wanted. */
export type Wish = { isEverything: boolean; only: TalkWho[] }

/** Where the view is put when the page holds other lines than before. */
type Opens = 'end' | 'first'

/** The lines the page holds, one stretch of the conversation. */
export type Stretch = Omit<Talk, 'is_afresh'> & {
  /** Counts the jumps: with another number the lines are not those of before. */
  jump: number
  opens: Opens
}

/** Which end of the stretch is let go when it grows too long. */
type Side = 'before' | 'after'

export type Held = {
  stretch: Stretch | null
  failed: string | null
  /** The lines before those held, and after them. */
  older: () => void
  newer: () => void
  /** The newest lines; the lines from a moment on; the lines from a row on. */
  toEnd: () => void
  toMoment: (at: number) => void
  toRow: (row: string) => void
}

/** Which lines are asked for, and where they join those held. */
type Question = { where: Record<string, string>; join: Side | 'afresh' }

type Paces = { secs: number; mostSecs: number; isFollowing: boolean }

/** The newest lines. */
const END: Question = { where: { end: '1' }, join: 'afresh' }

function asked(wish: Wish): URLSearchParams {
  const query = new URLSearchParams()
  if (wish.isEverything) query.set('everything', '1')
  if (wish.only.length > 0) query.set('only', wish.only.join(','))
  return query
}

async function answer(session: string, query: URLSearchParams, over: AbortSignal): Promise<Talk> {
  const signal = AbortSignal.any([over, AbortSignal.timeout(PATIENCE_MS)])
  const given = await fetch(`/api/session/${session}/talk?${query}`, { signal })
  const said = await given.json()
  if (!given.ok) throw new Error(String(said.error ?? given.status))
  return said as Talk
}

/** `held` with `more` joined to it at `side`, and no more lines than the page keeps. */
function joined(held: Stretch, more: Talk, side: Side): Stretch {
  const all = side === 'before' ? [...more.lines, ...held.lines] : [...held.lines, ...more.lines]
  const first = side === 'before' ? more.first : held.first
  const over = Math.max(all.length - KEEPS, 0)
  const { jump, opens } = held
  if (side === 'before') return { ...more, jump, opens, first, lines: all.slice(0, all.length - over) }
  return { ...more, jump, opens, first: first + over, lines: all.slice(over) }
}

/** Whether nothing stands after the lines held. */
export function hasEnd(of: Stretch): boolean {
  return of.first + of.lines.length >= of.of
}

/**
 * The conversation of `session`: opened at its newest lines, older and newer ones as they are asked
 * for, and what comes in while it is followed. One question at a time; one that failed is asked again
 * until one is answered, each time after twice as long, at most `mostSecs`.
 */
export function useTalk(session: string, wish: Wish, paces: Paces): Held {
  const [stretch, setStretch] = useState<Stretch | null>(null)
  const [failed, setFailed] = useState<string | null>(null)
  const [failures, setFailures] = useState(0)
  const now = useRef<Stretch | null>(null)
  const turn = useRef<AbortController | null>(null)
  /** The question that failed last; none once one was answered. */
  const missed = useRef<Question | null>(null)
  const { isEverything } = wish
  const only = wish.only.join(',')

  /** One question; a jump ends the one under way, any other waits for it. */
  const ask = useCallback(
    async ({ where, join }: Question) => {
      if (join === 'afresh') turn.current?.abort()
      else if (turn.current) return
      const mine = new AbortController()
      turn.current = mine
      const query = asked({ isEverything, only: only ? (only.split(',') as TalkWho[]) : [] })
      for (const [name, value] of Object.entries(where)) query.set(name, value)
      try {
        const said = await answer(session, query, mine.signal)
        if (mine.signal.aborted) return
        const before = now.current
        const isAfresh = join === 'afresh' || said.is_afresh || before === null
        const opens = where.at === undefined && where.id === undefined ? 'end' : 'first'
        now.current = isAfresh ? { ...said, jump: (before?.jump ?? 0) + 1, opens } : joined(before, said, join)
        setStretch(now.current)
        missed.current = null
        setFailed(null)
        setFailures(0)
      } catch (why) {
        if (mine.signal.aborted) return
        const isSilent = why instanceof TypeError || (why as Error).name === 'TimeoutError'
        setFailed(isSilent ? 'The program does not answer.' : (why as Error).message)
        setFailures((n) => n + 1)
        missed.current = { where, join }
      } finally {
        if (turn.current === mine) turn.current = null
      }
    },
    [session, isEverything, only],
  )

  useEffect(() => {
    void ask(END)
    return () => {
      turn.current?.abort()
      turn.current = null
    }
  }, [ask])

  const newer = useCallback(() => {
    const held = now.current
    const last: TalkLine | undefined = held?.lines.at(-1)
    if (last) void ask({ where: { after: last.row, n: String(last.n) }, join: 'after' })
    else void ask(END)
  }, [ask])
  const older = useCallback(() => {
    const first = now.current?.first ?? 0
    if (first > 0) void ask({ where: { before: String(first) }, join: 'before' })
  }, [ask])

  const { secs, mostSecs, isFollowing } = paces
  useEffect(() => {
    // What failed is asked again, also when nothing new is waited for.
    if (!isFollowing && failures === 0) return
    // While more is there than an answer holds, the next is asked for at once.
    const isBehind = stretch !== null && !hasEnd(stretch)
    const wait = failures > 0 ? Math.min(secs * 2 ** failures, mostSecs) : isBehind ? 0 : secs
    let timer: number | undefined
    const next = () => {
      window.clearTimeout(timer)
      timer = window.setTimeout(next, Math.max(wait, secs) * 1000)
      if (document.hidden || turn.current) return
      if (missed.current) void ask(missed.current)
      else newer()
    }
    timer = window.setTimeout(next, wait * 1000)
    document.addEventListener('visibilitychange', next)
    return () => {
      window.clearTimeout(timer)
      document.removeEventListener('visibilitychange', next)
    }
  }, [isFollowing, secs, mostSecs, failures, stretch, ask, newer])

  return {
    stretch,
    failed,
    older,
    newer,
    toEnd: useCallback(() => void ask(END), [ask]),
    toRow: useCallback((row: string) => void ask({ where: { id: row }, join: 'afresh' }), [ask]),
    toMoment: useCallback((at: number) => void ask({ where: { at: String(at) }, join: 'afresh' }), [ask]),
  }
}
