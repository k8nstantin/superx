import type { Operator } from '../generated/Operator'
import { Bars } from '../charts/Bars'
import { AsTable } from '../parts/AsTable'
import { Section } from '../parts/Section'

/** The operator's eight measures over thirty days, each with a bar for every day. */
export function OperatorSection({ operator }: { operator: Operator }) {
  const { tiles, notes } = operator
  const days = tiles[0]?.bars ?? []
  return (
    <Section title="You · 30 days" id="you">
      <div className="tiles">
        {tiles.map((tile) => (
          <div key={tile.name} className="tile">
            <span className="muted">{tile.name}</span>
            <span className="big">{tile.word}</span>
            <span className="small">{tile.line}</span>
            <Bars
              label={`${tile.name}, the last 30 days`}
              bars={tile.bars}
              colour="#5B82F0"
              last="#8FB0FF"
              width={210}
              height={38}
              round={2.7}
            />
          </div>
        ))}
      </div>
      {notes.map((note) => (
        <p key={note} className="small">
          {note}
        </p>
      ))}
      <AsTable
        head={['Day', ...tiles.map((tile) => tile.name)]}
        rows={days.map((day, place) => [day.when, ...tiles.map((tile) => tile.bars[place]?.said ?? '')])}
      />
    </Section>
  )
}
