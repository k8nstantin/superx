import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { TalkLine } from '../generated/TalkLine'
import type { TalkPart } from '../generated/TalkPart'
import type { TalkWho } from '../generated/TalkWho'
import { figure, useSize } from '../size'
import { Live } from '../status/Signs'
import { PartRow } from './PartRow'
import { NAMES, Sign } from './Sign'
import type { View } from './Strip'
import { hasEnd, type Held, type Stretch } from './useTalk'

/** So near an end of the box, in pixels, the next lines there are asked for. */
const NEAR = 600
/** So near its foot the view is at the newest line. */
const AT_END = 40

type Props = {
  held: Held
  stretch: Stretch
  colour: string
  isLive: boolean
  only: TalkWho[]
  mark: (who: TalkWho) => void
  /** Says which lines are in view, and whether the newest is. */
  seen: (view: View | null, isAtEnd: boolean) => void
}

/** Where the view stands: the first line in it, and how far its top is from the box's. */
type Anchor = { row: string; top: number } | null

/** The lines of the conversation, in a box that scrolls. */
export function Lines({ held, stretch, colour, isLive, only, mark, seen }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const anchor = useRef<Anchor>(null)
  const isAtEnd = useRef(true)
  const jump = useRef(0)
  const [range, setRange] = useState<[number, number]>([0, 0])
  const [wholes, setWholes] = useState<Record<string, TalkPart[] | string>>({})
  const { size } = useSize()
  const { older, newer } = held

  const look = useCallback(() => {
    const at = box.current
    if (!at) return
    const [top, foot] = [at.scrollTop, at.scrollTop + at.clientHeight]
    const rows = [...at.querySelectorAll<HTMLElement>('[data-n]')]
    const inView = rows.filter((row) => row.offsetTop + row.offsetHeight > top + 1 && row.offsetTop < foot - 1)
    const [first, last] = [inView[0], inView.at(-1)]
    if (!first || !last) return
    isAtEnd.current = hasEnd(stretch) && at.scrollHeight - foot < AT_END
    anchor.current = { row: first.dataset.row ?? '', top: first.offsetTop - top }
    const [from, to] = [Number(first.dataset.n), Number(last.dataset.n)]
    setRange((before) => (before[0] === from && before[1] === to ? before : [from, to]))
    seen(viewOf(stretch.lines, from - stretch.first, to - stretch.first), isAtEnd.current)
    if (top < NEAR) older()
    else if (at.scrollHeight - foot < NEAR && !hasEnd(stretch)) newer()
  }, [stretch, older, newer, seen])

  // New lines leave the view where it is: at the newest line, or at the line that was first in it.
  useLayoutEffect(() => {
    const at = box.current
    if (!at) return
    if (jump.current !== stretch.jump) {
      jump.current = stretch.jump
      isAtEnd.current = stretch.opens === 'end'
      anchor.current = stretch.opens === 'first' && stretch.lines[0] ? { row: stretch.lines[0].row, top: 0 } : null
    }
    const held = anchor.current
    const same = held && [...at.querySelectorAll<HTMLElement>('[data-row]')].find((row) => row.dataset.row === held.row)
    if (isAtEnd.current && hasEnd(stretch)) at.scrollTop = at.scrollHeight
    else if (held && same) at.scrollTop = same.offsetTop - held.top
    else at.scrollTop = 0
    look()
  }, [stretch, look])

  useEffect(() => {
    window.addEventListener('resize', look)
    return () => window.removeEventListener('resize', look)
  }, [look])

  const whole = async (row: string) => {
    try {
      const given = await fetch(`/api/line/${row}`)
      const said = await given.json()
      setWholes((all) => ({ ...all, [row]: given.ok ? said.parts : String(said.error) }))
    } catch {
      setWholes((all) => ({ ...all, [row]: 'The program does not answer.' }))
    }
  }
  const { lines, first, of } = stretch
  const most = Math.max(...lines.map((line) => (line.head ? figure(size, line.head.written).n : 0)), 1)
  const after = of - first - lines.length
  return (
    <section className="t-card">
      <div className="t-title">
        <h2>
          The conversation
          {of > 0 && ` · lines ${count(range[0] + 1)} to ${count(range[1] + 1)} of ${count(of)}`}
        </h2>
        <button type="button" className="t-button t-newest" onClick={held.toEnd}>
          {isLive && <Live size={14} />}
          Newest ↓
        </button>
      </div>
      <Legend present={stretch.present} only={only} mark={mark} colour={colour} />
      {stretch.begins !== null && <p className="t-note">{stretch.begins}</p>}
      {stretch.first_read !== null && (
        <p className="t-note">Still reading what was captured: {Math.floor(stretch.first_read * 100)}% so far. More lines come in.</p>
      )}
      <div className="t-lines" ref={box} onScroll={look} tabIndex={0} aria-label="The lines of the conversation">
        {first > 0 && (
          <button type="button" className="t-edge" onClick={older}>
            ↑ {count(first)} lines before
          </button>
        )}
        {of === 0 && <p className="t-note">No line of these is held.</p>}
        {lines.map((line, nth) => (
          <Line key={line.row} line={line} before={lines[nth - 1]} own={wholes[line.row]} most={most} whole={whole} />
        ))}
        {after > 0 && (
          <button type="button" className="t-edge" onClick={newer}>
            ↓ {count(after)} lines after
          </button>
        )}
      </div>
    </section>
  )
}

function count(n: number): string {
  return n.toLocaleString('en-US')
}

/** The moments of the first and the last of these lines that say one. */
function viewOf(lines: TalkLine[], from: number, to: number): View | null {
  const timed = lines.slice(Math.max(from, 0), to + 1).filter((line) => line.at !== null)
  const [first, last] = [timed[0], timed.at(-1)]
  if (!first || !last || first.at === null || last.at === null) return null
  return { from: first.at, to: last.at, time: (first.time ?? '').slice(0, 5) }
}

type LineProps = {
  line: TalkLine
  before: TalkLine | undefined
  /** The line with nothing folded once it was asked for; or why it was not given. */
  own: TalkPart[] | string | undefined
  most: number
  whole: (row: string) => void
}

function Line({ line, before, own, most, whole }: LineProps) {
  const parts = Array.isArray(own) ? own : line.parts
  return (
    <div data-n={line.n} data-row={line.row}>
      {parts.map((part, place) => (
        <PartRow
          key={place}
          line={line}
          part={part}
          isFirst={place === 0}
          isSameTime={before?.time === line.time && before?.day === line.day}
          most={most}
          whole={() => whole(line.row)}
        />
      ))}
      {typeof own === 'string' && <p className="t-note">The whole text could not be read: {own}</p>}
    </div>
  )
}

type LegendProps = { present: TalkWho[]; only: TalkWho[]; mark: (who: TalkWho) => void; colour: string }

/** What each sign stands for; a click on one shows its lines alone. */
function Legend({ present, only, mark, colour }: LegendProps) {
  return (
    <div className="t-legend" role="group" aria-label="Show these lines alone">
      {(Object.keys(NAMES) as TalkWho[]).map((who) => (
        <button
          key={who}
          type="button"
          aria-pressed={only.includes(who)}
          disabled={!present.includes(who)}
          title={present.includes(who) ? `Show “${NAMES[who]}” alone` : 'There is none in this session'}
          onClick={() => mark(who)}
        >
          <Sign who={who} colour={colour} size={14} />
          {NAMES[who]}
        </button>
      ))}
    </div>
  )
}
