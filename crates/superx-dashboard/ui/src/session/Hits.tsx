import type { Hit } from '../generated/Hit'
import { NAMES, Sign } from './Sign'
import type { Finding } from './useFind'

type Props = { of: Finding; words: string; colour: string; open: (row: string) => void; close: () => void }

/** The lines that hold the words, in the conversation's place; a click opens the conversation at one. */
export function Hits({ of, words, colour, open, close }: Props) {
  const { found, isLooking, failed, on } = of
  const n = found?.hits.length ?? 0
  return (
    <section className="t-card">
      <div className="t-title">
        <h2>
          {n.toLocaleString('en-US')} {n === 1 ? 'line' : 'lines'} with “{words}”{found?.next && ' so far'}
        </h2>
        <span className="t-note" role="status">
          {isLooking ? 'Looking…' : found && `${found.looked.toLocaleString('en-US')} lines looked through, the newest first`}
        </span>
        <button type="button" className="t-button t-newest" onClick={close}>
          Back to the conversation
        </button>
      </div>
      {failed !== null && <p className="s-said">The search failed: {failed}</p>}
      {found && found.first_read !== null && (
        <p className="t-note">Still reading what was captured: {Math.floor(found.first_read * 100)}% so far. Later lines are not looked through yet.</p>
      )}
      <div className="t-lines" tabIndex={0} aria-label="The lines found">
        {found?.hits.map((hit) => (
          <HitRow key={hit.row} of={hit} colour={colour} open={() => open(hit.row)} />
        ))}
        {found?.next && !isLooking && (
          <button type="button" className="t-edge" onClick={on}>
            Look on in the lines before
          </button>
        )}
      </div>
    </section>
  )
}

function HitRow({ of, colour, open }: { of: Hit; colour: string; open: () => void }) {
  return (
    <button type="button" className="t-hit" onClick={open}>
      <span className="t-when">{of.time}</span>
      <Sign who={of.who} colour={colour} size={16} />
      <span className="t-kind">{of.tool ?? NAMES[of.who]}</span>
      <span className="t-around">
        {of.before}
        <mark>{of.words}</mark>
        {of.after}
      </span>
    </button>
  )
}
