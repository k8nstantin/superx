import type { Contexts } from '../generated/Contexts'
import { FillChart } from '../charts/FillChart'
import { AsTable } from '../parts/AsTable'
import { Legend } from '../parts/Legend'
import { Section } from '../parts/Section'
import { useSize } from '../size'

/** The sessions that stored the most, reply by reply. */
export function ContextsSection({ contexts }: { contexts: Contexts }) {
  const { size } = useSize()
  const { sessions } = contexts
  const rows = sessions.flatMap((one) => one.replies.map((reply) => [one.name, reply.hover]))
  return (
    <Section title="How sessions fill their context">
      {sessions.length === 0 ? (
        <p className="muted">No session stored a context in 24 hours.</p>
      ) : (
        <>
          <div className="scroll">
            <FillChart sessions={sessions} size={size} />
          </div>
          <Legend kinds={contexts.legend} />
          <AsTable head={['Session', 'Reply']} rows={rows} />
        </>
      )}
    </Section>
  )
}
