import { useEffect, useRef, useState } from 'react'
import type { SessionHead } from '../generated/SessionHead'
import { Seg } from '../status/Seg'
import { bytesSaid, fileName, keepChoices, lastChoices, pick, save, type Choices } from './save'

const INCLUDE: Choices['include'][] = ['conversation', 'everything']
const TOOLS: Choices['tools'][] = ['full', 'first', 'out']
const FORM: Choices['form'][] = ['txt', 'md', 'jsonl']

/** What became of the last export. */
type Went = { kind: 'writing'; bytes: number } | { kind: 'saved'; said: string } | { kind: 'failed'; why: string }

type Props = { of: SessionHead; close: () => void }

/** The choices of an export, and how far it is. */
export function ExportDialog({ of, close }: Props) {
  const box = useRef<HTMLDialogElement>(null)
  const [choices, setChoices] = useState<Choices>(lastChoices)
  const [words, setWords] = useState('')
  const [went, setWent] = useState<Went | null>(null)
  useEffect(() => box.current?.showModal(), [])
  const isWriting = went?.kind === 'writing'
  const choose = (part: Partial<Choices>) => {
    const next = { ...choices, ...part }
    setChoices(next)
    keepChoices(next)
  }
  const start = async () => {
    try {
      const name = fileName(of.session, of.short, choices.form)
      const file = await pick(name, choices.form)
      if (file === null) return
      setWent({ kind: 'writing', bytes: 0 })
      const asked = new URLSearchParams({ ...choices, only: words.trim() })
      const address = `/api/session/${of.session}/export?${asked}`
      const done = await save(address, file, name, (bytes) => setWent({ kind: 'writing', bytes }))
      const as = file === 'none' ? name : file.name
      setWent({ kind: 'saved', said: `Saved as ${as}: ${done.holds} · ${bytesSaid(done.bytes)}` })
    } catch (why) {
      setWent({ kind: 'failed', why: why instanceof Error ? why.message : String(why) })
    }
  }
  return (
    <dialog className="t-dialog" ref={box} onClose={close} onCancel={(event) => isWriting && event.preventDefault()}>
      <h3>Export this conversation</h3>
      <div className="t-form">
        <span>Include</span>
        <Seg
          name="Include"
          of={['The conversation', 'Everything']}
          chosen={INCLUDE.indexOf(choices.include)}
          choose={(place) => choose({ include: INCLUDE[place] })}
        />
        <span>What tools answered</span>
        <Seg
          name="What tools answered"
          of={['In full', `First ${of.tool_lines} lines`, 'Left out']}
          chosen={TOOLS.indexOf(choices.tools)}
          choose={(place) => choose({ tools: TOOLS[place] })}
        />
        <span>Form</span>
        <Seg
          name="Form"
          of={['Plain text', 'Markdown', 'As captured']}
          chosen={FORM.indexOf(choices.form)}
          choose={(place) => choose({ form: FORM[place] })}
        />
        <label htmlFor="only">Only rows with</label>
        <input
          id="only"
          type="text"
          className="t-input"
          placeholder="words, or nothing for all"
          value={words}
          onChange={(event) => setWords(event.target.value)}
        />
      </div>
      {went && (
        <p className={went.kind === 'failed' ? 's-said' : 't-note'} role="status">
          {went.kind === 'writing' && (went.bytes === 0 ? 'Asking for the session…' : `Writing… ${bytesSaid(went.bytes)}`)}
          {went.kind === 'saved' && went.said}
          {went.kind === 'failed' && `Nothing was saved: ${went.why}`}
        </p>
      )}
      <div className="t-ends">
        <button type="button" className="t-button is-ghost" disabled={isWriting} onClick={() => box.current?.close()}>
          Close
        </button>
        <button type="button" className="t-button" disabled={isWriting} onClick={() => void start()}>
          Download
        </button>
      </div>
    </dialog>
  )
}
