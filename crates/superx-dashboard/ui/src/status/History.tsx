import type { Day } from '../generated/Day'
import type { History as Held } from '../generated/History'
import type { Minute } from '../generated/Minute'
import { figure, useSize } from '../size'
import { Card } from './Card'
import { BLUE, short } from './draw'
import { Donut } from './Donut'
import { Heat } from './Heat'
import { Part } from './Part'
import { Rows } from './Rows'

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']
const HOURS = Array.from({ length: 24 }, (_, hour) => String(hour).padStart(2, '0'))
/** How many models the ring holds; the others are one part of it. */
const SLICES = 8

/** All the program holds: by day, by hour of the week, by model and by agent. */
export function History({ history }: { history: Held }) {
  const { size } = useSize()
  const all = `since ${history.since}`
  const n = (model: Held['models'][number]) => figure(size, model.written).n
  const slices = history.models.slice(0, SLICES).map((model) => ({ name: model.name, colour: model.colour, n: n(model) }))
  const rest = history.models.slice(SLICES).reduce((sum, model) => sum + n(model), 0)
  if (rest > 0) slices.push({ name: 'the rest', colour: '#8E9CCB', n: rest })
  const whole = slices.reduce((sum, slice) => sum + slice.n, 0)
  return (
    <Part id="history" name="History">
      <div className="s-grid">
        <Card title="The work calendar" span={7} of={all}>
          <Calendar days={history.days} />
        </Card>
        <Card title="Which models did the work" span={5} of={all}>
          <Donut of={slices} middle={short(whole)} />
        </Card>
        <Card title="When the agents work" span={7} of={all}>
          <Heat rows={DAYS} columns={HOURS} values={history.week} what="rows" />
        </Card>
        <Card title="Who did the work" span={5} of={all}>
          <Rows of={history.agents} />
        </Card>
        <Card title="Activity, events per minute" span={12} of={`last ${history.minutes.length} minutes`}>
          <Lately minutes={history.minutes} />
        </Card>
      </div>
    </Part>
  )
}

/** A cell for each day, a column for each week. */
function Calendar({ days }: { days: Day[] }) {
  const most = Math.max(...days.map((day) => day.rows), 1)
  const first = days[0]?.weekday ?? 0
  const weeks = Math.ceil((days.length + first) / 7)
  const wide = 780 / Math.max(weeks, 1)
  return (
    <svg viewBox="0 0 820 158" width="100%" role="img" aria-label="Rows captured on each day">
      {DAYS.map((name, down) => (
        <text key={name} x="0" y={down * 19 + 16}>
          {down % 2 === 1 ? name : ''}
        </text>
      ))}
      {days.map((day, place) => {
        const week = Math.floor((place + first) / 7)
        return (
          <g key={day.name}>
            <rect
              x={week * wide + 34}
              y={day.weekday * 19 + 4}
              width={wide - 4}
              height="16"
              rx="3"
              fill={BLUE}
              fillOpacity={0.12 + 0.88 * Math.sqrt(day.rows / most)}
            >
              <title>{`${day.name}: ${short(day.rows)} rows`}</title>
            </rect>
            {day.month !== null && (
              <text x={week * wide + 34} y="154">
                {day.month}
              </text>
            )}
          </g>
        )
      })}
    </svg>
  )
}

function Lately({ minutes }: { minutes: Minute[] }) {
  const most = Math.max(...minutes.map((minute) => minute.n), 1)
  const step = 1200 / Math.max(minutes.length - 1, 1)
  const line = minutes.map((minute, at) => `L${at * step} ${130 - (minute.n / most) * 115}`).join('')
  return (
    <svg viewBox="0 0 1200 150" width="100%" role="img" aria-label={`Messages in each of the last ${minutes.length} minutes`}>
      <path d={`M0 130${line}L1200 130Z`} fill={BLUE} fillOpacity="0.25" stroke={BLUE} strokeWidth="2" />
      {minutes.map((minute, at) => (
        <g key={at}>
          <rect x={at * step - step / 2} y="0" width={step} height="130" fill="transparent">
            <title>{`${minute.name}: ${minute.n} messages`}</title>
          </rect>
          {at % 10 === 0 && (
            <text x={at * step} y="147">
              {minute.name}
            </text>
          )}
        </g>
      ))}
    </svg>
  )
}
