import type { Arena } from '../generated/Arena'
import type { Quality } from '../generated/Quality'
import { ArenaChart } from '../charts/ArenaChart'
import { AsTable } from '../parts/AsTable'
import { Drawn } from '../parts/Legend'
import { address } from '../parts/Opens'
import { Section } from '../parts/Section'
import { useSize } from '../size'

/**
 * Which model, which effort: every one that answered a turn in thirty days,
 * as a mark. Without `quality` it is the picture alone: its page has the table.
 */
export function ArenaSection({ arena, quality }: { arena: Arena; quality?: Quality }) {
  const { size } = useSize()
  const rows = quality?.rows.map((row) => [
    row.name,
    row.is_too_few ? `${row.turns}, too few to judge` : row.turns,
    ...row.cells.map((cell) => (size === 'one' && cell.one !== null ? cell.one : cell.said)),
  ])
  return (
    <Section title="Which model, which effort · 30 days" more={quality && arena.opens} right={<Marks size={size} />} isDark>
      {arena.marks.length === 0 ? (
        <p className="muted">No model answered a turn of yours in 30 days.</p>
      ) : (
        <div className="scroll">
          <ArenaChart arena={arena} size={size} opens={quality ? address(arena.opens) : null} />
        </div>
      )}
      {quality && rows && <AsTable head={['Model and effort', 'Turns from you', ...quality.columns]} rows={rows} />}
    </Section>
  )
}

/** What the marks of the arena mean. */
function Marks({ size }: { size: string }) {
  return (
    <div className="legend">
      <Drawn word="running now">
        <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
          <circle className="pulse" cx="8" cy="8" r="4" fill="#3DDC84" />
          <circle cx="8" cy="8" r="4" fill="#3DDC84" />
        </svg>
      </Drawn>
      <Drawn word="size: your turns">
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
          <circle cx="7" cy="7" r="7" fill="#8FB0FF" />
        </svg>
      </Drawn>
      <Drawn word="share thinking">
        <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
          <circle cx="10" cy="10" r="5" fill="#8FB0FF" />
          <circle cx="10" cy="10" r="8.4" fill="none" stroke="#fff" strokeWidth="2.2" strokeDasharray="18 60" transform="rotate(-90 10 10)" />
        </svg>
      </Drawn>
      <Drawn word={size === 'one' ? 'as counted' : 'in one size'}>
        <svg width="26" height="14" viewBox="0 0 26 14" aria-hidden="true">
          <path d="M2 7H18" stroke="#fff" strokeOpacity="0.6" strokeDasharray="2 3" />
          <circle cx="20" cy="7" r="3.6" fill="#0A1A58" stroke="#fff" strokeWidth="1.6" />
        </svg>
      </Drawn>
      <Drawn word="too few turns">
        <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
          <circle cx="9" cy="9" r="7" fill="none" stroke="#B9C8F7" strokeWidth="1.6" strokeDasharray="3 3" />
        </svg>
      </Drawn>
    </div>
  )
}
