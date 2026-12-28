import type { ReactNode } from 'react'
import type { TalkWho } from '../generated/TalkWho'

const CARD = '#10267A'
const SOFT = '#B9C8F7'
/** The colour of what the model did, when no line says which model. */
export const NO_MODEL = '#D5DDF5'

/** What each sign stands for, in the order the legend has them. */
export const NAMES: Record<TalkWho, string> = {
  you: 'you',
  queued: 'you, queued',
  stopped: 'you stopped it',
  wrote: 'wrote',
  thought: 'thought',
  called: 'called',
  answered: 'answered',
  failed: 'failed',
  refused: 'refused',
  program: "the agent's program",
  emptied: 'context emptied',
  carried: 'carried over',
  pull: 'pull request',
  helper: 'helper agent',
}

const round = { strokeLinecap: 'round', strokeLinejoin: 'round' } as const
const line = { fill: 'none', stroke: SOFT, strokeWidth: 1.7, ...round } as const
const ring = { fill: 'none', stroke: SOFT, strokeWidth: 1.6 } as const

function cross(colour: string): ReactNode {
  return (
    <>
      <circle cx="8" cy="8" r="7.2" fill={CARD} />
      <path d="M3.6 3.6l8.8 8.8M12.4 3.6l-8.8 8.8" stroke={colour} strokeWidth="2.6" strokeLinecap="round" />
    </>
  )
}

function drawn(who: TalkWho, colour: string): ReactNode {
  switch (who) {
    case 'you':
      return <path d="M8 2.2 14.6 13.6H1.4Z" fill="#fff" />
    case 'queued':
      return <path d="M8 3.4 13.4 12.8H2.6Z" fill="none" stroke="#fff" strokeWidth="1.8" strokeLinejoin="round" />
    case 'stopped':
      return <rect x="2.5" y="2.5" width="11" height="11" rx="2" fill="#FF5C5C" />
    case 'wrote':
      return <circle cx="8" cy="8" r="5.5" fill={colour} />
    case 'thought':
      return <circle cx="8" cy="8" r="4.4" fill={CARD} stroke={colour} strokeWidth="2.2" />
    case 'called':
      return (
        <>
          <rect x="2" y="2" width="12" height="12" rx="3" fill={CARD} stroke={SOFT} strokeWidth="1.6" />
          <path d="M6.3 5.3 9.2 8l-2.9 2.7" {...line} />
        </>
      )
    case 'answered':
      return <path d="M4 2.5v6.5h7.5M8.6 6l3 3-3 3" {...line} />
    case 'failed':
      return cross('#FF5C5C')
    case 'refused':
      return cross('#FFC83D')
    case 'program':
      return <path d="M8 3.6 12.4 8 8 12.4 3.6 8Z" fill={CARD} stroke="#5B7BE0" strokeWidth="1.6" strokeLinejoin="round" />
    case 'emptied':
      return (
        <>
          <rect x="2.5" y="2" width="4" height="12" rx="1" fill={SOFT} />
          <rect x="9.5" y="10" width="4" height="4" rx="1" fill={SOFT} />
        </>
      )
    case 'carried':
      return <path d="M2.5 4h11M2.5 8h11M2.5 12h6.5" {...line} />
    case 'pull':
      return (
        <>
          <circle cx="4.2" cy="3.8" r="2" {...ring} />
          <circle cx="11.8" cy="12.2" r="2" {...ring} />
          <path d="M4.2 5.8v8.2M6.4 3.8h3.2a2.2 2.2 0 0 1 2.2 2.2v4.2" {...ring} strokeLinecap="round" />
        </>
      )
    case 'helper':
      return (
        <>
          <path d="M3 2v8a3 3 0 0 0 3 3h7" fill="none" stroke={SOFT} strokeWidth="1.7" strokeLinecap="round" />
          <circle cx="13" cy="13" r="1.6" fill={SOFT} />
        </>
      )
  }
}

type Props = { who: TalkWho; colour: string; size: number }

/** The sign of one form of line. */
export function Sign({ who, colour, size }: Props) {
  return (
    <svg className="t-sign" width={size} height={size} viewBox="0 0 16 16" aria-hidden="true">
      {drawn(who, colour)}
    </svg>
  )
}
