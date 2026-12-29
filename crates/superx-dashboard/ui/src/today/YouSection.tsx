import type { You } from '../generated/You'
import { Radar } from '../charts/Radar'
import { AsTable } from '../parts/AsTable'
import { Drawn } from '../parts/Legend'
import { address } from '../parts/Opens'
import { Section } from '../parts/Section'

/** You, today against your usual day; `isAlone` is the picture alone. */
export function YouSection({ you, isAlone = false }: { you: You; isAlone?: boolean }) {
  const marks = (
    <div className="legend">
      <Drawn word="last 24 hours">
        <span className="square shape-mark" />
      </Drawn>
      <Drawn word="your usual day">
        <span className="dashed" />
      </Drawn>
    </div>
  )
  return (
    <Section title="You · today against your usual day" more={isAlone ? undefined : you.opens} right={marks}>
      <Radar spokes={you.spokes} usualAt={you.usual_at} opens={isAlone ? null : address(you.opens)} />
      {!isAlone && (
      <AsTable
        head={['Measure', 'Last 24 hours', 'Against your usual day']}
        rows={you.spokes.map((spoke) => [spoke.name, spoke.word, spoke.said])}
      />
      )}
    </Section>
  )
}
