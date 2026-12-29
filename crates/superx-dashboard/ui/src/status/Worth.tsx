import type { Rate } from '../generated/Rate'
import type { Week } from '../generated/Week'
import type { Weeks } from '../generated/Weeks'
import { figure, useSize, type Size } from '../size'
import { Colours } from './Colours'
import { short, whole } from './draw'

const WIDTH = 760
const HEIGHT = 250
const TOP = 34
const BASE = 214
const BAR = 96
/** How many models the legend names. */
const NAMED = 5
const TOO_LITTLE = 'too little to say'

const WORDS = ['no', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight']
const inWords = (n: number) => WORDS[n] ?? String(n)

const rate = (size: Size, of: Rate): number | null => (size === 'one' && of.one !== null ? of.one : of.n)

/** Is the work worth the tokens: the lines that stayed for a million tokens written, week by week. */
export function Worth({ worth }: { worth: Weeks }) {
  const { size } = useSize()
  const now = worth.each[worth.each.length - 1]
  if (!now) return null
  const [mine, usual] = [rate(size, now.rate), rate(size, worth.all)]
  const times = mine !== null && usual !== null && usual > 0 ? mine / usual : null
  return (
    <section className="s-worth" id="worth">
      <h2>Is the work worth the tokens · {worth.each.length} weeks</h2>
      <div className="s-answer">
        <b>{mine === null ? '—' : short(mine)}</b>
        <span>
          lines kept
          <br />
          for 1M tokens written · this week
        </span>
        {times !== null && (
          <span className="s-chip" style={{ background: times >= 1 ? '#3EE08B' : '#FFC53D' }}>
            {times >= 1 ? '▲' : '▼'} {times.toFixed(1)}× your {inWords(worth.each.length)} weeks
          </span>
        )}
      </div>
      <Chart worth={worth} size={size} usual={usual} />
      <WentIn weeks={worth.each} size={size} />
      <Colours of={models(worth.each)} />
    </section>
  )
}

/** The models with the most tokens of those weeks. */
function models(weeks: Week[]): [string, string][] {
  const all = new Map<string, { colour: string; n: number }>()
  for (const model of weeks.flatMap((week) => week.models)) {
    const before = all.get(model.name)?.n ?? 0
    all.set(model.name, { colour: model.colour, n: before + model.written.n })
  }
  const most = [...all].sort(([, a], [, b]) => b.n - a.n).slice(0, NAMED)
  return most.map(([name, { colour }]) => [colour, name])
}

function Chart({ worth, size, usual }: { worth: Weeks; size: Size; usual: number | null }) {
  const rates = worth.each.map((week) => rate(size, week.rate))
  const most = Math.max(...rates.map((n) => n ?? 0), usual ?? 0, 1) * 1.08
  const column = WIDTH / worth.each.length
  const y = (n: number) => BASE - ((BASE - TOP) * Math.max(n, 0)) / most
  return (
    <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} width="100%" role="img" aria-label="Lines kept for a million tokens written, by week">
      <defs>
        <filter id="s-glow" x="-50%" y="-20%" width="200%" height="140%">
          <feGaussianBlur stdDeviation="7" result="b" />
          <feMerge>
            <feMergeNode in="b" />
            <feMergeNode in="SourceGraphic" />
          </feMerge>
        </filter>
      </defs>
      <line x1="0" y1={BASE} x2={WIDTH} y2={BASE} stroke="#2C459F" />
      {worth.each.map((week, place) => (
        <Bar
          key={week.name}
          week={week}
          said={rates[place] ?? null}
          x={column * place + column / 2}
          high={Math.max(BASE - y(rates[place] ?? 0), 3)}
          isNow={place === worth.each.length - 1}
        />
      ))}
      {usual !== null && (
        <>
          <line x1="0" y1={y(usual)} x2={WIDTH} y2={y(usual)} stroke="#8FB0FF" strokeWidth="2" strokeDasharray="6 6" />
          <text x="2" y={y(usual) - 8} fontSize="12.5" fill="#8FB0FF">
            all {inWords(worth.each.length)} weeks · {short(usual)}
          </text>
        </>
      )}
    </svg>
  )
}

type BarProps = { week: Week; said: number | null; x: number; high: number; isNow: boolean }

function Bar({ week, said, x, high, isNow }: BarProps) {
  const top = BASE - high
  const apart = week.apart[0]
  const others = week.apart.length - 1
  return (
    <g>
      <path
        d={`M${x - BAR / 2} ${BASE} V${top + Math.min(high, 6)} a6 6 0 0 1 6 -6 H${x + BAR / 2 - 6} a6 6 0 0 1 6 6 V${BASE} Z`}
        fill={isNow ? '#FFFFFF' : '#C8CEE6'}
        filter={isNow ? 'url(#s-glow)' : undefined}
      >
        <title>{`${week.name}: ${whole(week.kept)} lines kept · ${week.written.whole}`}</title>
      </path>
      <text x={x} y={top - 10} textAnchor="middle" fontFamily="'Space Grotesk',system-ui" fontSize={said === null ? 13 : isNow ? 26 : 20} fontWeight="700" fill="#F4F7FF">
        {said === null ? TOO_LITTLE : short(said)}
      </text>
      <text x={x} y={BASE + 22} textAnchor="middle" fontSize="13" fontWeight={isNow ? 700 : 500} fill={isNow ? '#F4F7FF' : '#B9C8F7'}>
        {week.name}
      </text>
      {apart && (
        <g>
          <title>{week.apart.map((one) => `${whole(one.lines)} lines on ${one.when}`).join('\n')}</title>
          {[0, 5, 10].map((down) => (
            <path key={down} d={`M${x - 92} ${top - 48 + down}l14 -3.5v3l-14 3.5Z`} fill="#FFC53D" />
          ))}
          <text x={x - 72} y={top - 40} fontSize="12" fill="#FFC53D">
            {short(apart.lines)} lines on {apart.when}
            {others > 0 && ` and ${others} more`}, drawn apart
          </text>
        </g>
      )}
    </g>
  )
}

/** Under each week: its tokens by model, and what was kept and written. */
function WentIn({ weeks, size }: { weeks: Week[]; size: Size }) {
  const most = Math.max(...weeks.map((week) => figure(size, week.written).n), 1)
  return (
    <div className="s-worth-in" style={{ gridTemplateColumns: `repeat(${weeks.length}, 1fr)` }}>
      {weeks.map((week) => (
        <div key={week.name}>
          <div className="s-worth-bar" style={{ width: `${Math.max((100 * figure(size, week.written).n) / most, 2)}%` }}>
            {week.models.map((model) => (
              <i
                key={model.name}
                title={`${model.name}: ${figure(size, model.written).short}`}
                style={{ flex: `${figure(size, model.written).n} 0 0`, background: model.colour }}
              />
            ))}
          </div>
          <div>
            <b>{short(week.kept)}</b> lines kept
            <br />
            <b>{figure(size, week.written).short}</b> tokens written
          </div>
        </div>
      ))}
    </div>
  )
}
