import { Activity, useCallback, useEffect, useState } from 'react'
import type { SessionHead } from '../generated/SessionHead'
import type { TalkWho } from '../generated/TalkWho'
import { SizeHolder, useSize } from '../size'
import { Menu } from '../status/Menu'
import { Seg } from '../status/Seg'
import { Live, Paused } from '../status/Signs'
import '../status/status.css'
import { usePage } from '../usePage'
import { ExportDialog } from './ExportDialog'
import { Hits } from './Hits'
import { Lines } from './Lines'
import './session.css'
import { NO_MODEL } from './Sign'
import { Strip, type View } from './Strip'
import { useFind } from './useFind'
import { useTalk } from './useTalk'

/** Until the head says how often to ask. */
const BEFORE_HEAD_SECS = 5

/** The page of one session: its conversation, live. */
export function SessionPage({ session }: { session: string }) {
  return (
    <SizeHolder>
      <Conversation session={session} />
    </SizeHolder>
  )
}

function Conversation({ session }: { session: string }) {
  const { page: head, failed } = usePage<SessionHead>(`/api/session/${session}`)
  const [isEverything, setEverything] = useState(false)
  const [only, setOnly] = useState<TalkWho[]>([])
  const [view, setView] = useState<View | null>(null)
  const [isAtEnd, setAtEnd] = useState(true)
  const [typed, setTyped] = useState('')
  const [isExporting, setExporting] = useState(false)
  const words = typed.trim()
  const finding = useFind(session, words, isEverything)
  const secs = head?.page_secs ?? BEFORE_HEAD_SECS
  const goesOn = head?.goes_on ?? true
  const paces = { secs, mostSecs: head?.retry_max_secs ?? secs, isFollowing: goesOn && isAtEnd }
  const held = useTalk(session, { isEverything, only }, paces)
  const [goTo, setGoTo] = useState<string | null>(null)
  const { toRow } = held
  useEffect(() => {
    // After the marks were taken away: the line may be none of those they showed.
    if (goTo === null || only.length > 0) return
    toRow(goTo)
    setGoTo(null)
  }, [goTo, only, toRow])
  const seen = useCallback((next: View | null, atEnd: boolean) => {
    setView((before) => (before?.from === next?.from && before?.to === next?.to ? before : next))
    setAtEnd(atEnd)
  }, [])
  const mark = (who: TalkWho) =>
    setOnly((marks) => (marks.includes(who) ? marks.filter((one) => one !== who) : [...marks, who]))
  useEffect(() => {
    if (head) document.title = `${head.product} · ${head.key ?? head.short} · SuperX`
  }, [head])
  const isLive = head?.state === 'running'
  const why = held.failed ?? failed
  return (
    <div className="s-app t-app">
      <Menu page={head} open="sessions" />
      <main className="s-main t-main">
        <Top
          head={head}
          isEverything={isEverything}
          choose={setEverything}
          typed={typed}
          type={setTyped}
          save={() => setExporting(true)}
        />
        {why !== null && (
          <p className="s-said" role="status">
            {why}
          </p>
        )}
        {head && <Head of={head} />}
        {head?.strip && (
          <Strip
            of={head.strip}
            view={words === '' ? view : null}
            isLive={isLive}
            open={(at) => {
              setTyped('')
              held.toMoment(at)
            }}
          />
        )}
        {words !== '' && (
          <Hits
            of={finding}
            words={words}
            colour={head?.colour ?? NO_MODEL}
            open={(row) => {
              setOnly([])
              setTyped('')
              setGoTo(row)
            }}
            close={() => setTyped('')}
          />
        )}
        {held.stretch && (
          // Behind a search the conversation stays as it was left: its place, and what was opened in it.
          <Activity mode={words === '' ? 'visible' : 'hidden'}>
            <Lines
              held={held}
              stretch={held.stretch}
              colour={head?.colour ?? NO_MODEL}
              isLive={isLive}
              only={only}
              mark={mark}
              seen={seen}
            />
          </Activity>
        )}
        {head && isExporting && <ExportDialog of={head} close={() => setExporting(false)} />}
      </main>
    </div>
  )
}

type TopProps = {
  head: SessionHead | null
  isEverything: boolean
  choose: (isEverything: boolean) => void
  /** What is typed into the search. */
  typed: string
  type: (typed: string) => void
  save: () => void
}

function Top({ head, isEverything, choose, typed, type, save }: TopProps) {
  const { size, choose: chooseSize } = useSize()
  return (
    <div className="s-top">
      <a className="t-back" href="/sessions">
        ← All sessions
      </a>
      <span className="s-space" />
      <Seg
        name="Which lines"
        of={['Conversation', 'Everything']}
        chosen={isEverything ? 1 : 0}
        choose={(place) => choose(place === 1)}
      />
      <input
        type="search"
        className="t-input t-search"
        placeholder="Search this conversation"
        aria-label="Search this conversation"
        value={typed}
        onChange={(event) => type(event.target.value)}
      />
      <button type="button" className="t-button" disabled={head === null} onClick={save}>
        Export
      </button>
      {head && (
        <Seg
          name="How tokens are counted"
          of={['As counted', 'In one size']}
          chosen={size === 'one' && head.one_size.is_known ? 1 : 0}
          choose={(place) => chooseSize(place === 1 ? 'one' : 'counted')}
          closed={head.one_size.is_known ? null : 1}
          title={head.one_size.said}
        />
      )}
    </div>
  )
}

const STATES = { running: 'Running', paused: 'Paused', ended: 'Ended' }

/** What the session is of, how it stands, and who works in it. */
function Head({ of }: { of: SessionHead }) {
  const task = [of.key, of.title].filter((one) => one !== null)
  return (
    <div className="t-of">
      <span className="t-who">
        {of.state === 'running' && <Live size={18} />}
        {of.state === 'paused' && <Paused />}
        <h1>{of.product}</h1>
        <span className="t-task" title={of.session}>
          {task.length > 0 ? task.join(' · ') : of.short}
        </span>
      </span>
      <span className="t-state">
        {STATES[of.state]} <span>· {of.ago}</span>
      </span>
      {of.model !== null && (
        <span className="t-mind">
          <i className="t-square is-large" style={{ background: of.colour }} />
          {of.model}
          {of.effort !== null && ` · ${of.effort}`}
        </span>
      )}
    </div>
  )
}
