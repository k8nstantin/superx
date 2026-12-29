import { useState, type ReactNode } from 'react'
import type { Folded } from '../generated/Folded'
import type { ReplyHead } from '../generated/ReplyHead'
import type { TalkLine } from '../generated/TalkLine'
import type { TalkPart } from '../generated/TalkPart'
import { Num } from '../parts/Num'
import { figure, useSize } from '../size'
import { NO_MODEL, Sign } from './Sign'

type Props = {
  line: TalkLine
  part: TalkPart
  /** Whether it is the first of its line: the time and the reply's head stand there. */
  isFirst: boolean
  /** The time of the line before is the same. */
  isSameTime: boolean
  /** The most tokens a reply in view wrote. */
  most: number
  /** Asks for the line with nothing of it folded. */
  whole: () => void
}

/** One part of a line, in the columns of the conversation: when, its sign, itself, and who wrote it. */
export function PartRow({ line, part, isFirst, isSameTime, most, whole }: Props) {
  const spine = line.colour ?? '#2C459F'
  const wide = line.colour === null ? '2px' : '3px'
  const pad = part.who === 'you' || part.who === 'queued' ? 10 : part.who === 'wrote' ? 6 : 2
  return (
    <div className="t-row" style={{ '--pad': `${pad}px` } as React.CSSProperties}>
      <span className="t-time" title={line.day === null ? undefined : `${line.day}, ${line.time}`}>
        {isFirst && !isSameTime && line.time}
      </span>
      <span className="t-spine" style={{ background: `linear-gradient(${spine}, ${spine}) center / ${wide} 100% no-repeat` }}>
        <Sign who={line.is_helper && part.who === 'wrote' ? 'helper' : part.who} colour={line.colour ?? NO_MODEL} size={16} />
      </span>
      <div className="t-body">
        {line.is_helper && isFirst && <span className="t-label">helper agent</span>}
        <Body part={part} whole={whole} />
      </div>
      <div className="t-head">{isFirst && line.head && <Head of={line.head} most={most} />}</div>
    </div>
  )
}

/** The model, its effort and the tokens it wrote. */
function Head({ of, most }: { of: ReplyHead; most: number }) {
  const { size } = useSize()
  const long = Math.max((60 * figure(size, of.written).n) / Math.max(most, 1), 2)
  return (
    <span className="t-reply">
      <span className="t-mind">
        <i className="t-square" style={{ background: of.colour }} />
        {of.model}
        {of.effort !== null && ` · ${of.effort}`}
      </span>
      <svg width="60" height="6" viewBox="0 0 60 6" aria-hidden="true">
        <rect width="60" height="6" rx="3" fill="#263E98" />
        <rect width={Math.min(long, 60)} height="6" rx="3" fill="#8FB0FF" />
      </svg>
      <b>
        <Num of={of.written} /> written
      </b>
    </span>
  )
}

function Body({ part, whole }: { part: TalkPart; whole: () => void }): ReactNode {
  const { who, words } = part
  switch (who) {
    case 'you':
    case 'queued':
      return (
        <div className={`t-you ${who === 'queued' ? 'is-queued' : ''}`}>
          <div className="t-caps">{who === 'you' ? 'YOU' : 'YOU · QUEUED WHILE IT WORKED'}</div>
          <Words of={words} whole={whole} className="t-turn" />
        </div>
      )
    case 'stopped':
      return <Said of="You stopped it" />
    case 'wrote':
      return <Words of={words} whole={whole} className="t-wrote" />
    case 'thought':
      return (
        <div className="t-thought">
          <span className="t-label">thought</span>
          {words.text !== '' && <Words of={words} whole={whole} className="t-thinking" />}
        </div>
      )
    case 'called':
      return <Called part={part} whole={whole} />
    case 'answered':
      return <Opens lead={null} of={words} whole={whole} />
    case 'failed':
      return <Opens lead={<b>failed</b>} of={words} whole={whole} />
    case 'refused':
      return <Opens lead={<b>refused by {part.by}</b>} of={words} whole={whole} />
    case 'emptied':
      return (
        <div className="t-thin">
          <b>context emptied</b>
          <span className="t-dashes" />
        </div>
      )
    case 'carried':
      return <Opens lead={<span className="t-label">carried over when the context was emptied</span>} of={words} whole={whole} />
    case 'pull':
      return <Said of={`pull request ${part.name ?? ''}`} />
    case 'program':
    case 'helper':
      return (
        <div className="t-program">
          <Opens
            lead={<span className="t-label">{part.name}</span>}
            first={part.said}
            of={words}
            whole={whole}
          />
        </div>
      )
  }
}

function Said({ of }: { of: string }) {
  return (
    <div className="t-thin">
      <b>{of}</b>
    </div>
  )
}

/** A text that stands open; of a folded one its beginning, and a click for all of it. */
function Words({ of, whole, className }: { of: Folded; whole: () => void; className: string }) {
  return (
    <div className={className}>
      {of.text}
      {of.is_folded && <More of={of} whole={whole} />}
    </div>
  )
}

function More({ of, whole }: { of: Folded; whole: () => void }) {
  return (
    <button type="button" className="t-more" onClick={whole}>
      … show all {of.chars.toLocaleString('en-US')} characters
    </button>
  )
}

function Block({ of, whole }: { of: Folded; whole: () => void }) {
  return (
    <pre className="t-block">
      {of.text}
      {of.is_folded && <More of={of} whole={whole} />}
    </pre>
  )
}

function Chars({ n }: { n: number }) {
  return n > 0 && <span className="t-chars">{n.toLocaleString('en-US')} characters</span>
}

function Chevron({ isOpen }: { isOpen: boolean }) {
  return (
    <svg className="t-sign" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
      <path d={isOpen ? 'M4 6l4 4 4-4' : 'M6 4l4 4-4 4'} fill="none" stroke="#8FB0FF" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function firstLine(text: string): string {
  return (text.split('\n').find((line) => line.trim() !== '') ?? '').trim().slice(0, 300)
}

type OpensProps = {
  lead: ReactNode
  /** What stands in the row, when it is not the first line of the text. */
  first?: string | null
  of: Folded
  whole: () => void
}

/** One row that opens to its text. */
function Opens({ lead, first, of, whole }: OpensProps) {
  const [isOpen, setOpen] = useState(false)
  if (of.chars === 0) return <div className="t-thin">{lead ?? <span className="t-label">no text</span>}</div>
  return (
    <>
      <button type="button" className="t-thin" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>
        {lead}
        <span className="t-first">{first ?? firstLine(of.text)}</span>
        <Chars n={of.chars} />
        <Chevron isOpen={isOpen} />
      </button>
      {isOpen && <Block of={of} whole={whole} />}
    </>
  )
}

/** A call: its tool and what the model says it is for; open, its fields. */
function Called({ part, whole }: { part: TalkPart; whole: () => void }) {
  const [isOpen, setOpen] = useState(false)
  return (
    <>
      <button type="button" className="t-thin" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>
        <span className="t-tool">{part.name}</span>
        <span className="t-what">{part.said === null ? '' : firstLine(part.said)}</span>
        <Chars n={part.words.chars} />
        <Chevron isOpen={isOpen} />
      </button>
      {isOpen &&
        part.fields.map((field) => (
          <div key={field.name}>
            <div className="t-caps t-field">{field.name.toUpperCase()}</div>
            <Block of={field.value} whole={whole} />
          </div>
        ))}
    </>
  )
}
