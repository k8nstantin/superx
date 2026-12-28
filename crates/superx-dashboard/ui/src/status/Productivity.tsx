import type { Group } from '../generated/Group'
import type { Stats } from '../generated/Stats'
import { figure, useSize } from '../size'
import { Card } from './Card'
import { Columns, type Series } from './Columns'
import { BLUE, BLUE_DEEP, colourAt, each, fixed, GREEN, GREY, percent, short, spell, tokens, YELLOW } from './draw'
import { Coloured, Grid } from './Grid'
import { Keys } from './Keys'
import { Part } from './Part'

type Props = { stats: Stats; said: string }

/** How many products have a colour of their own over time; the rest is one. */
const COLOURED = 7

/** What the work took, and what came back. */
export function Productivity({ stats, said }: Props) {
  const { size } = useSize()
  const { totals, fleet, slots } = stats
  const { all } = totals
  const names = slots.map((slot) => slot.name)
  return (
    <Part id="productivity" name="Productivity">
      <div className="s-grid">
        <Card title="What the work took, and what came back" span={12} of={said}>
          <Keys
            of={[
              ['Tokens a landed line', tokens(size, totals.a_landed_line)],
              ['Tokens a merge', tokens(size, totals.a_merge)],
              ['Landed an hour', short(each(totals.landed, totals.active_hours))],
              ['Written · landed', `${short(all.added)} · ${short(totals.landed)}`],
              ['Thinking', percent(all.thinking)],
              ['While you were away', tokens(size, totals.away), 'tokens written'],
            ]}
          />
        </Card>
        <Card title="Burn over time, by repository" span={6} of={said}>
          <Columns names={names} series={burn(stats, (of) => figure(size, of).n)} />
        </Card>
        <Card title="The token mix" span={6} of={said}>
          <Columns
            names={names}
            series={[
              { name: 'read from the cache', colour: BLUE_DEEP, values: slots.map((slot) => figure(size, slot.cached).n) },
              { name: 'sent new', colour: BLUE, values: slots.map((slot) => figure(size, slot.fresh).n) },
            ]}
            line={{ name: 'thinking', colour: YELLOW, values: slots.map((slot) => figure(size, slot.thinking).n) }}
          />
        </Card>
        <Card title="How hard it was working" span={6} of={said}>
          <Columns
            names={names}
            series={[{ name: 'lines written', colour: BLUE, values: slots.map((slot) => slot.added) }]}
            line={{ name: 'sessions open', colour: GREEN, values: slots.map((slot) => slot.sessions), isStepped: true }}
          />
        </Card>
        <Card title="Where the burn went" span={6} of={said}>
          <Grid
            head={['Product', 'Written', 'Share', 'Lines', 'Tokens a line', 'Tests', 'Fails']}
            lines={fleet.products.map((one) => ({ key: one.name, cells: went(one, tokens(size, one.written), tokens(size, one.a_line)) }))}
          />
        </Card>
        <Harder stats={stats} said={said} />
        <Card title="The human half of the loop" of={said}>
          <Keys
            of={[
              ['Your turns', totals.turns],
              ['Turns an hour', fixed(each(totals.turns, totals.active_hours))],
              ['Span without you', spell(totals.alone_secs)],
              ['Stepped in', totals.stepped_in],
            ]}
          />
        </Card>
      </div>
    </Part>
  )
}

const went = (one: Group, written: string, aLine: string) => [
  one.name,
  written,
  percent(one.share),
  `+${short(one.added)}`,
  aLine,
  one.test_runs,
  one.fails,
]

/** Tokens written over time: the products with the most, and the rest as one. */
function burn(stats: Stats, n: (of: NonNullable<Stats['slots'][number]['products'][string]>) => number): Series[] {
  const { slots, fleet } = stats
  const own = fleet.products.slice(0, COLOURED).map((one) => one.name)
  const of = (slot: Stats['slots'][number], name: string) => {
    const amount = slot.products[name]
    return amount === undefined ? 0 : n(amount)
  }
  const series = own.map((name, place) => ({
    name,
    colour: colourAt(place, name),
    values: slots.map((slot) => of(slot, name)),
  }))
  const others = fleet.products.slice(COLOURED).map((one) => one.name)
  if (others.length === 0) return series
  const rest = slots.map((slot) => others.reduce((sum, name) => sum + of(slot, name), 0))
  return [...series, { name: 'the rest', colour: GREY, values: rest }]
}

function Harder({ stats, said }: Props) {
  const { size } = useSize()
  return (
    <Card title="Does thinking harder pay?" span={8} of={said}>
      <Grid
        head={['Model and effort', 'Rows', 'Written', 'Thinking', 'Lines', 'Tokens a line', 'Tests failed', 'Stepped in']}
        lines={stats.fleet.minds.map(({ group, stepped_in }) => ({
          key: group.name,
          cells: [
            <Coloured colour={group.colour}>{group.name}</Coloured>,
            group.replies,
            tokens(size, group.written),
            percent(group.thinking),
            `+${short(group.added)}`,
            tokens(size, group.a_line),
            `${group.failed_tests} of ${short(group.passed + group.failed_tests)}`,
            stepped_in,
          ],
        }))}
      />
    </Card>
  )
}
