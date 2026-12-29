import type { Lamp } from '../generated/Lamp'
import type { Section } from '../generated/Section'
import type { Tone } from '../generated/Tone'
import { Light } from '../parts/Light'

const PLACE: Record<Section, string> = {
  'Running now': 'running',
  Tokens: 'tokens',
  Quality: 'quality',
  Deviations: 'deviations',
  Fleet: 'fleet',
  Systems: 'systems',
}

const RING: Record<Tone, string> = { good: '#3A57B8', look: '#FFC53D', bad: '#FF6B7A', not_known: '#3A57B8' }

/** The lamps the page added to those of the dashboard before it. */
const NEW = new Set(['Tokens spent, nothing left', 'Unchecked work', 'Agents on the same branch', 'Adapters'])

/** A lamp for each thing that can need a look; a click goes to the section that says more. */
export function Warnings({ lamps }: { lamps: Lamp[] }) {
  const count = (tone: Tone) => lamps.filter((lamp) => lamp.tone === tone).length
  return (
    <section className="s-now" id="warnings">
      <div className="s-head">
        <h2>Warnings</h2>
        <span className="s-space" />
        <span className="s-counts">
          <Light tone="bad" size={12} /> {count('bad')} <Light tone="look" size={12} /> {count('look')}{' '}
          <Light tone="good" size={12} /> {count('good')}
          {count('not_known') > 0 && (
            <>
              <Light tone="not_known" size={12} /> {count('not_known')}
            </>
          )}
        </span>
      </div>
      <div className="s-lamps">
        {lamps.map((lamp) => (
          <a
            key={lamp.name}
            className="s-lamp"
            href={`#${PLACE[lamp.opens]}`}
            title={[`${lamp.name}: ${lamp.word}`, lamp.hover].filter(Boolean).join('\n')}
            style={{ boxShadow: `inset 0 0 0 1.5px ${RING[lamp.tone]}` }}
          >
            <Light tone={lamp.tone} size={18} />
            <div>
              <div className="s-lamp-name">
                {lamp.name}
                {NEW.has(lamp.name) && <sup> new</sup>}
              </div>
              <div className="s-lamp-word">{lamp.word}</div>
            </div>
          </a>
        ))}
      </div>
    </section>
  )
}
