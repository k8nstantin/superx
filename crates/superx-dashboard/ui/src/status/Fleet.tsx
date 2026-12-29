import type { Group } from '../generated/Group'
import type { Product } from '../generated/Product'
import type { Stats } from '../generated/Stats'
import type { Table } from '../generated/Table'
import type { Tone } from '../generated/Tone'
import { sentence, useSize } from '../size'
import { Card } from './Card'
import { Columns } from './Columns'
import { BLUE, colourAt, GREEN, GREY, NONE, percent, RED, short, tokens, YELLOW } from './draw'
import { Coloured, Grid } from './Grid'
import { Part } from './Part'
import { Rows } from './Rows'

/** A score under this needs a look. */
const GOOD_SCORE = 70

const added = (group: Group) => `+${short(group.added)}`
const tests = (group: Group) => `${short(group.passed)} / ${group.failed_tests}`

type Props = { stats: Stats; said: string; work: Table | null }

/** Who worked on what: products, agents, efforts, models, branches and sessions side by side. */
export function Fleet({ stats, said, work }: Props) {
  const { size } = useSize()
  const { fleet, slots } = stats
  const byLines = [...fleet.products].sort((a, b) => b.added - a.added)
  return (
    <Part id="fleet" name="Fleet">
      <div className="s-grid">
        <Card title="Work by product and task" span={12} of="30 days">
          {work ? work.products.map((product) => <Tasks key={product.name} product={product} />) : <span className="s-cap">being counted</span>}
        </Card>
        <Card title="Agent productivity and its tokens" span={12} of={said}>
          <Grid
            head={['Agent', 'Sessions', 'Products', 'Lines', 'Churn', 'Unasked', 'Tests', 'Read fresh', 'Written', 'Tokens a line', 'Fails']}
            lines={fleet.agents.map((one) => ({
              key: one.name,
              cells: [
                one.name,
                one.sessions,
                one.products,
                added(one),
                percent(one.churn),
                percent(one.unasked),
                tests(one),
                tokens(size, one.fresh),
                tokens(size, one.written),
                tokens(size, one.a_line),
                one.fails,
              ],
            }))}
          />
        </Card>
        <Card title="Reasoning level against outcome" span={6} of={said}>
          <Grid
            head={['Effort', 'Rows', 'Lines', 'Thinking', 'Tokens a line', 'Tests', 'Fails']}
            lines={fleet.efforts.map((one) => ({
              key: one.name,
              cells: [one.name, one.replies, added(one), percent(one.thinking), tokens(size, one.a_line), tests(one), one.fails],
            }))}
          />
        </Card>
        <Card title="Model against model" span={6} of={said}>
          <Grid
            head={['Model', 'Lines', 'Tokens a line', 'Undone', 'Fails']}
            lines={fleet.models.map((one) => ({
              key: one.name,
              cells: [<Coloured colour={one.colour}>{one.name}</Coloured>, added(one), tokens(size, one.a_line), one.undone, one.fails],
            }))}
          />
        </Card>
        <Branches of={fleet.branches} said={said} />
        <Card title="Repos worked" span={6} of={said}>
          <Grid
            head={['Product', 'Rows', 'Lines', 'Files', 'New', 'Tests', 'Fails']}
            lines={fleet.products.map((one) => ({
              key: one.name,
              cells: [one.name, one.replies, added(one), one.files, one.new_files, one.test_runs, one.fails],
            }))}
          />
        </Card>
        <Sessions stats={stats} said={said} />
        <Card title="Where the work went, lines by product" span={5} of={said}>
          <Rows
            of={byLines.map((one) => ({
              name: one.name,
              n: one.added,
              colour: colourAt(fleet.products.indexOf(one), one.name),
            }))}
          />
        </Card>
        <Card title="Where the work went, lines by hour" span={7} of={said}>
          <Columns
            names={slots.map((slot) => slot.name)}
            series={[{ name: 'lines written', colour: BLUE, values: slots.map((slot) => slot.added) }]}
            height={150}
          />
        </Card>
      </div>
    </Part>
  )
}

const CHECKED: Record<Tone, string> = { good: GREEN, look: YELLOW, bad: RED, not_known: GREY }

function Tasks({ product }: { product: Product }) {
  const { size } = useSize()
  return (
    <>
      <div className="s-product-name">
        {product.name} <span className="s-cap">{sentence(size, product.line)}</span>
      </div>
      <Grid
        head={['Task', 'Stage', 'Model', 'Tokens written', 'Checked', 'Stayed']}
        left={[1, 2, 4]}
        lines={product.tasks.map((task) => ({
          key: `${task.key} ${task.title ?? ''}`,
          cells: [
            <span className="s-task" title={task.title ?? undefined}>
              <b>{task.key}</b> {task.title}
            </span>,
            task.stage,
            task.minds,
            tokens(size, task.written),
            <>
              <span style={{ color: CHECKED[task.checked] }}>●</span> {task.checked_said}
            </>,
            task.stayed,
          ],
        }))}
      />
    </>
  )
}

function Branches({ of, said }: { of: Group[]; said: string }) {
  const score = (group: Group) => {
    if (group.score === null) return <b style={{ color: GREY }}>{NONE}</b>
    return <b style={{ color: group.score < GOOD_SCORE ? YELLOW : GREEN }}>{Math.round(group.score)}</b>
  }
  const green = (group: Group) => percent(group.test_runs > 0 && group.passed + group.failed_tests > 0 ? group.passed / (group.passed + group.failed_tests) : null)
  return (
    <Card title="Branches, worst first" span={6} of={said}>
      <Grid
        head={['Branch', 'Score', 'Unasked', 'Lines', 'Rework', 'Tests', 'Fails']}
        lines={of.map((one, place) => ({
          // Two products can have a branch of one name.
          key: `${place} ${one.name}`,
          cells: [one.name, score(one), percent(one.unasked), added(one), percent(one.churn), green(one), one.fails],
        }))}
      />
    </Card>
  )
}

function Sessions({ stats, said }: { stats: Stats; said: string }) {
  const { size } = useSize()
  const { sessions } = stats.fleet
  return (
    <>
      <Card title="Sortie log" span={7} of={said}>
        <Grid
          head={['Session', 'Took off', 'Airtime', 'Rows', 'Lines', 'Written']}
          lines={sessions.map((one) => ({
            key: one.who.opens,
            opens: one.who.opens,
            cells: [
              <>
                {one.who.name} <span className="s-cap">{one.who.short}</span>
              </>,
              one.began,
              `${(one.secs / 3600).toFixed(1)} h`,
              one.messages,
              `+${short(one.added)}`,
              tokens(size, one.written),
            ],
          }))}
        />
      </Card>
      <Card title="Busiest sessions" span={5} of={said}>
        <Rows
          of={sessions.map((one, place) => ({
            name: `${one.who.name} · ${one.who.short}`,
            whole: one.who.opens,
            n: one.messages,
            colour: colourAt(place),
          }))}
        />
      </Card>
    </>
  )
}
