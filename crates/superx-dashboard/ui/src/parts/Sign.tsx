import type { State } from '../generated/State'
import type { Tone } from '../generated/Tone'

const SIGNS: Record<Tone, { path: string; colour: string; word: string }> = {
  good: { path: 'M4 10l4 4l8 -9', colour: '#3DDC84', word: 'Good' },
  look: { path: 'M10 4v7M10 15v.5', colour: '#FFC83D', word: 'Needs a look' },
  bad: { path: 'M5 5l10 10M15 5l-10 10', colour: '#FF5C5C', word: 'Broken' },
  not_known: { path: 'M7 7.5a3 3 0 1 1 4 2.8c-.8.4-1 .9-1 1.7M10 15.5v.5', colour: '#B9C8F7', word: 'Not known' },
}

/** Whether something is right: a sign, its colour and, for a reader aloud, a word. */
export function Sign({ tone }: { tone: Tone }) {
  const { path, colour, word } = SIGNS[tone]
  return (
    <svg className="sign" width="20" height="20" viewBox="0 0 20 20" role="img" aria-label={word}>
      <path d={path} fill="none" stroke={colour} strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

const STATES: Record<State, string> = { running: 'Running', paused: 'Paused', ended: 'Ended' }

/** What a session is: a dot in its colour, always with a word. */
export function StateDot({ state, word }: { state: State; word?: string }) {
  return (
    <span className="state">
      <span className={`dot ${state}`} />
      {word ?? STATES[state]}
    </span>
  )
}
