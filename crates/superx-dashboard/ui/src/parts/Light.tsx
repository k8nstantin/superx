import type { Tone } from '../generated/Tone'

type Drawn = { word: string; glow: string; shape: string; fill: string; sign: string; ink: string }

/** Green and round, yellow and three-cornered, red and square; what is not known is a hollow ring. */
const LIGHTS: Record<Tone, Drawn> = {
  good: {
    word: 'Good',
    glow: 'rgba(61,220,132,.7)',
    shape: 'M11 1a10 10 0 1 0 0 20a10 10 0 1 0 0 -20Z',
    fill: '#3DDC84',
    sign: 'M6.3 11.4l3.2 3.1 6.2-6.8',
    ink: '#06263A',
  },
  look: {
    word: 'Needs a look',
    glow: 'rgba(255,200,61,.75)',
    shape: 'M11 1.8 21 19.6H1Z',
    fill: '#FFC83D',
    sign: 'M11 8v5.6M11 16.4v.4',
    ink: '#3A2A00',
  },
  bad: {
    word: 'Broken',
    glow: 'rgba(255,92,92,.75)',
    shape: 'M6.5 1.5h9a5 5 0 0 1 5 5v9a5 5 0 0 1 -5 5h-9a5 5 0 0 1 -5 -5v-9a5 5 0 0 1 5 -5Z',
    fill: '#FF5C5C',
    sign: 'M7 7l8 8M15 7l-8 8',
    ink: '#3A0000',
  },
  not_known: {
    word: 'Not known',
    glow: 'rgba(185,200,247,.5)',
    shape: 'M11 2.2a8.8 8.8 0 1 0 0 17.6a8.8 8.8 0 1 0 0 -17.6Z',
    fill: 'none',
    sign: 'M8.4 8.6a2.7 2.7 0 1 1 3.7 2.5c-.8.4-1.1.9-1.1 1.7M11 15.6v.4',
    ink: '#B9C8F7',
  },
}

/** Whether something is right: a sign with its own shape and colour and, for a reader aloud, a word. */
export function Light({ tone, size = 22 }: { tone: Tone; size?: number }) {
  const { word, glow, shape, fill, sign, ink } = LIGHTS[tone]
  return (
    <svg
      className="sign"
      width={size}
      height={size}
      viewBox="0 0 22 22"
      role="img"
      aria-label={word}
      style={{ filter: `drop-shadow(0 0 6px ${glow})` }}
    >
      <path d={shape} fill={fill} stroke={fill === 'none' ? ink : fill} strokeWidth={fill === 'none' ? 1.8 : 1.4} strokeLinejoin="round" />
      <path d={sign} fill="none" stroke={ink} strokeWidth="2.3" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}
