import type { Advised } from '../generated/Advised'
import { Section } from '../parts/Section'
import { Sign } from '../parts/Sign'

/** The sentences whose condition holds. */
export function AdviceSection({ advice }: { advice: Advised[] }) {
  return (
    <Section title="What could be better" line="Largest estimated cost first.">
      {advice.length === 0 && <p className="muted">Nothing stands out.</p>}
      <div className="advice">
        {advice.map((one, place) => (
          <div key={place} className="advised">
            <span className="about">
              <Sign tone="look" />
              {one.title}
            </span>
            <span className="amount">{one.amount}</span>
            <span title={one.cost?.whole}>{one.cost_said}.</span>
            <span className="muted">{one.text}</span>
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
