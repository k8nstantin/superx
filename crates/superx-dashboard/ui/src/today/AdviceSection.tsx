import type { Advised } from '../generated/Advised'
import { Said } from '../parts/Said'
import { Section } from '../parts/Section'
import { Sign } from '../parts/Sign'

/** The sentences whose condition holds. */
export function AdviceSection({ advice }: { advice: Advised[] }) {
  return (
    <Section title="What could be better" id="better">
      {advice.length === 0 && <p className="muted">Nothing stands out.</p>}
      <div className="advice">
        {advice.map((one, place) => (
          <div key={place} className="advised">
            <span className="about">
              <Sign tone="look" />
              {one.title}
            </span>
            <span className="amount">
              <Said of={one.amount} />
            </span>
            <span className="muted">
              <Said of={one.text} />
            </span>
            {one.quote && (
              <span className="muted">
                Your last turn before that: <q>{one.quote}</q>
              </span>
            )}
          </div>
        ))}
      </div>
    </Section>
  )
}
