import type { ClockTicks } from '../generated/ClockTicks'
import type { DayClock } from '../generated/DayClock'
import type { Today } from '../generated/Today'
import { ClockChart } from '../charts/ClockChart'
import { AsTable } from '../parts/AsTable'
import { Square } from '../parts/Legend'
import { Num } from '../parts/Num'
import { useSize } from '../size'
import { Tile } from '../today/Tile'

/** The last 24 hours as a clock, and beside it a tile for each session that runs or is paused. */
export function LastDay({ today }: { today: Today | null }) {
  const { size } = useSize()
  return (
    <section className="card dark last-day" id="day" aria-label="The last 24 hours">
      {today ? (
        <>
          <ClockChart clock={today.clock} size={size} />
          <div className="last-day-beside">
            <Marks clock={today.clock} />
            <div className="last-day-tiles">
              {today.running.cards.map((card) => (
                <Tile key={card.session} card={card} />
              ))}
              {today.running.none !== null && <p className="session none">{today.running.none}</p>}
            </div>
          </div>
          <AsTable head={['When', 'What', 'Tokens written']} rows={rows(today.clock)} />
        </>
      ) : (
        <p className="last-day-coming" role="status">
          The last 24 hours are being counted
        </p>
      )}
    </section>
  )
}

/** All the clock draws, as rows: the bars, the usual day, the turns and the stops. */
function rows(clock: DayClock): string[][] {
  const hour = (at: number) => `${String(at).padStart(2, '0')}:00`
  return [
    ...clock.slots.flatMap((slot) => slot.parts.map((part) => [slot.when, part.model, part.said])),
    ...clock.usual.map((written, at) => [`${hour(at)} to ${hour((at + 1) % 24)}`, 'a quarter hour of your usual day', written.short]),
    ...[clock.turns, clock.stops].flatMap((of) => of.ticks.map((tick) => [tick.when, of.each, ''])),
  ]
}

/** What the clock's colours and lines stand for, each with its number. */
function Marks({ clock }: { clock: DayClock }) {
  return (
    <div className="clock-marks">
      <div className="legend">
        {clock.models.map((model) => (
          <span key={model.name}>
            <Square colour={model.colour} />
            {model.name}
            <b>
              <Num of={model.written} />
            </b>
          </span>
        ))}
      </div>
      <div className="legend">
        <Ticks of={clock.turns} name="turn" />
        <Ticks of={clock.stops} name="stop" />
        <span title="Your usual day: for each hour, the middle one of the 29 days before today">
          <span className="dashed" />
          usual day
        </span>
      </div>
    </div>
  )
}

function Ticks({ of, name }: { of: ClockTicks; name: string }) {
  return (
    <span title={of.hover}>
      <i className={`clock-tick ${name}`} />
      {of.said}
    </span>
  )
}
