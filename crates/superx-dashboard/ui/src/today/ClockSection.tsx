import type { ClockTicks } from '../generated/ClockTicks'
import type { DayClock } from '../generated/DayClock'
import { ClockChart } from '../charts/ClockChart'
import { AsTable } from '../parts/AsTable'
import { Square } from '../parts/Legend'
import { Num } from '../parts/Num'
import { Section } from '../parts/Section'
import { useSize } from '../size'

/** Which model wrote, and when: the range on the face of a clock. */
export function ClockSection({ clock }: { clock: DayClock }) {
  const { size } = useSize()
  return (
    <Section title={`Which model, when · ${clock.said}`} right={<Marks clock={clock} />} isDark>
      <div className="clock">
        <ClockChart clock={clock} size={size} />
      </div>
      <AsTable head={['When', 'What', 'Tokens written']} rows={rows(clock)} />
    </Section>
  )
}

/** All the clock draws, as rows: the bars, the usual day, the turns and the stops. */
function rows(clock: DayClock): string[][] {
  const hour = (at: number) => `${String(at).padStart(2, '0')}:00`
  return [
    ...clock.slots.flatMap((slot) => slot.parts.map((part) => [slot.when, part.model, part.said])),
    ...clock.usual.map((written, at) => [`${hour(at)} to ${hour((at + 1) % 24)}`, 'a quarter hour of your usual day', written.short]),
    ...[clock.turns, clock.stops].flatMap((of) => of.ticks.map((tick) => [tick.when, tick.said, ''])),
  ]
}

/** What the clock's colours and lines stand for, each with its number. */
function Marks({ clock }: { clock: DayClock }) {
  return (
    <div className="legends clock-marks">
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
