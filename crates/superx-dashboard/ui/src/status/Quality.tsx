import type { Stats } from '../generated/Stats'
import type { Tool } from '../generated/Tool'
import { useSize } from '../size'
import { Card } from './Card'
import { Colours } from './Colours'
import { Columns } from './Columns'
import { BLUE, each, GREEN, GREY, NONE, RED, short, spell, tokens, WHITE, YELLOW } from './draw'
import { Grid } from './Grid'
import { Keys } from './Keys'
import { Part } from './Part'

type Props = { stats: Stats; said: string }

/** Whether the calls and the tests held, when they did not, and what was waited for. */
export function Quality({ stats, said }: Props) {
  const { size } = useSize()
  const { totals, quality, slots } = stats
  const { all } = totals
  const boxes: [string, string | number, string][] = [
    ['Tests passed', short(all.passed), GREEN],
    ['Tests failed', all.failed_tests, RED],
    ['Compile errors', totals.compile_errors, YELLOW],
    ['Edit → verify', spell(quality.checked_secs), WHITE],
    ['Rewritten after', quality.lived_secs === null ? 'none seen' : spell(quality.lived_secs), WHITE],
    ['Contexts emptied', totals.emptied, WHITE],
  ]
  return (
    <Part id="quality" name="Quality">
      <div className="s-grid">
        {boxes.map(([name, word, colour]) => (
          <div key={name} className="s-card" style={{ gridColumn: 'span 2' }}>
            <span className="s-cap">{name}</span>
            <span className="s-num" style={{ color: colour }}>
              {word}
            </span>
          </div>
        ))}
        <Card title="Quality over time" span={8} of={said}>
          <Columns
            names={slots.map((slot) => slot.name)}
            series={[
              { name: 'tests passed', colour: GREEN, values: slots.map((slot) => slot.passed) },
              { name: 'tests failed', colour: RED, values: slots.map((slot) => slot.failed) },
            ]}
            line={{ name: 'calls that failed', colour: YELLOW, values: slots.map((slot) => slot.fails) }}
          />
        </Card>
        <WhyTheChurn stats={stats} said={said} />
        <DidItWork tools={quality.tools} said={said} />
        <Card title="When it goes wrong" span={6} of={said}>
          <Columns
            names={quality.hours.map((hour) => hour.name)}
            series={[{ name: 'calls', colour: BLUE, values: quality.hours.map((hour) => hour.calls) }]}
            line={{
              name: 'share that failed',
              colour: RED,
              values: quality.hours.map((hour) => (hour.failed ?? 0) * 100),
              unit: '%',
            }}
          />
        </Card>
        <Card title="Contexts emptied, by session" span={6} of={said}>
          <Grid
            head={['Session', 'Times', 'Largest context when emptied']}
            lines={quality.emptied.map((one) => ({
              key: one.who.opens,
              opens: one.who.opens,
              cells: [one.who.name, one.times, one.largest ? tokens(size, one.largest) : NONE],
            }))}
          />
        </Card>
        <Card title="Waiting on operations" span={6} of={said}>
          {quality.waits.length > 0 ? (
            <Grid
              head={['Waited on', 'Times', 'In all', 'Longest']}
              lines={quality.waits.map((one) => ({ key: one.name, cells: [one.name, one.times, one.all, one.longest] }))}
            />
          ) : (
            <span className="s-cap">Nothing waited.</span>
          )}
        </Card>
      </div>
    </Part>
  )
}

function WhyTheChurn({ stats, said }: Props) {
  const { asked_lines: asked, own_lines: own } = stats.totals
  return (
    <Card title="Why the churn" of={said}>
      <span className="s-lane s-ground" style={{ height: 22 }}>
        <i style={{ width: `${(each(asked, asked + own) ?? 0) * 100}%`, background: BLUE }} />
        {own > 0 && <i style={{ flex: 1, background: YELLOW }} />}
      </span>
      <Keys
        of={[
          ['You asked', `${asked} lines`],
          ['Its own', `${own} lines`],
        ]}
      />
      <Colours
        of={[
          [BLUE, 'you asked'],
          [YELLOW, 'its own'],
        ]}
      />
    </Card>
  )
}

/** The calls of each tool, by what became of them. */
function DidItWork({ tools, said }: { tools: Tool[]; said: string }) {
  const all = (tool: Tool) => tool.answered + tool.failed + tool.refused + tool.open
  const most = Math.max(...tools.map(all), 1)
  const width = (n: number) => (n > 0 ? `${Math.max((n / most) * 100, 1)}%` : 0)
  return (
    <Card title="Did the calls work?" span={6} of={said}>
      {tools.map((tool) => (
        <div
          key={tool.name}
          className="s-row"
          title={`${tool.name}: ${tool.answered} answered, ${tool.failed} failed, ${tool.refused} refused, ${tool.open} without an answer yet`}
        >
          <span className="s-cut">{tool.name}</span>
          <span className="s-lane">
            <i style={{ width: width(tool.answered), background: GREEN }} />
            <i style={{ width: width(tool.failed), background: RED }} />
            <i style={{ width: width(tool.refused), background: YELLOW }} />
            <i style={{ width: width(tool.open), background: GREY }} />
          </span>
          <b>
            {tool.answered}
            {tool.failed > 0 && (
              <>
                {' · '}
                <span style={{ color: '#FF9C9C' }}>{tool.failed} failed</span>
              </>
            )}
          </b>
        </div>
      ))}
      <Colours
        of={[
          [GREEN, 'answered'],
          [RED, 'failed'],
          [YELLOW, 'refused'],
          [GREY, 'no answer yet'],
        ]}
      />
    </Card>
  )
}
