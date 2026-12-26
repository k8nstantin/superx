import type { ReactNode } from 'react'
import type { Card } from '../generated/Card'
import type { Running } from '../generated/Running'
import { Bars } from '../charts/Bars'
import { AsTable } from '../parts/AsTable'
import { Square } from '../parts/Legend'
import { Num } from '../parts/Num'
import { Section } from '../parts/Section'
import { StateDot } from '../parts/Sign'

const CHART = 'Replies in the last two hours'

/** A card for each session that runs or is paused, and those that ended. */
export function RunningSection({ running }: { running: Running }) {
  const { cards, ended } = running
  const first = cards[0]
  return (
    <Section title={running.title} line={running.line}>
      <div className="cards">
        {cards.map((card) => (
          <SessionCard key={card.session} card={card} />
        ))}
      </div>
      {ended.length > 0 && (
        <div className="gone">
          <span className="small">Ended in the last 24 hours</span>
          {ended.map((one) => (
            <span key={one.session} title={one.session}>
              <StateDot state="ended" word={one.product} />
              <span className="small">{one.line}</span>
            </span>
          ))}
        </div>
      )}
      {first && (
        <AsTable
          head={[CHART, ...cards.map((card) => `${card.product}, ${card.task}`)]}
          rows={first.bars.map((bar, place) => [bar.when, ...cards.map((card) => card.bars[place]?.said ?? '')])}
        />
      )}
    </Section>
  )
}

function SessionCard({ card }: { card: Card }) {
  return (
    <div className="session" title={card.session}>
      <div className="row">
        <b>
          <StateDot state={card.state} />
        </b>
        <span className="muted">{card.ago}</span>
      </div>
      <div className="where">
        <span className="product">
          <Square colour={card.colour} />
          {card.product}
        </span>
        <span>{card.task}</span>
        <span className="small">{card.branch ?? 'no branch'}</span>
      </div>
      <div className={`doing ${card.state}`}>{card.doing}</div>
      <Bars label={CHART} bars={card.bars} colour={card.colour} width={330} height={40} round={4} />
      <span className="small">{CHART}</span>
      <div className="facts">
        <Fact name="Model" under={card.effort ?? ''}>
          {card.model}
        </Fact>
        <Fact name="Tokens written" under={card.thinking}>
          <Num of={card.written} />
        </Fact>
        <Fact name="Working time" under={card.replies}>
          <Num of={card.time} />
        </Fact>
      </div>
      <div className="context">
        <span className="muted">Context</span>
        {card.context !== null && (
          <span className="track">
            <span style={{ width: `${card.context * 100}%`, background: '#8FB0FF' }} />
          </span>
        )}
        <b>{card.context_said}</b>
      </div>
    </div>
  )
}

function Fact({ name, under, children }: { name: string; under: string; children: ReactNode }) {
  return (
    <span className="fact">
      <span className="small">{name}</span>
      <b>{children}</b>
      <span className="small">{under}</span>
    </span>
  )
}
