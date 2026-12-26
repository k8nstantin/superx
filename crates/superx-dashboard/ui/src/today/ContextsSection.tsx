import type { Contexts } from '../generated/Contexts'
import { FillChart } from '../charts/FillChart'
import { AsTable } from '../parts/AsTable'
import { Legend } from '../parts/Legend'
import { Section } from '../parts/Section'

/** The sessions that stored the most, reply by reply. */
export function ContextsSection({ contexts }: { contexts: Contexts }) {
  const { sessions } = contexts
  const rows = sessions.flatMap((one) => one.replies.map((reply) => [one.name, reply.hover]))
  return (
    <Section title="How sessions fill their context" line={contexts.line}>
      {sessions.length === 0 ? (
        <p className="muted">No session stored a context in 24 hours.</p>
      ) : (
        <>
          <div className="scroll">
            <FillChart sessions={sessions} />
          </div>
          <Legend kinds={contexts.legend} />
          <AsTable head={['Session', 'Reply']} rows={rows} />
        </>
      )}
    </Section>
  )
}
