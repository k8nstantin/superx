import type { Named } from '../generated/Named'
import type { Stats } from '../generated/Stats'
import { useSize } from '../size'
import { Card } from './Card'
import { Columns } from './Columns'
import { BLUE, each, fixed, GREEN, NONE, percent, short, spell, tokens, whole, YELLOW } from './draw'
import { Grid } from './Grid'
import { Keys } from './Keys'
import { Part } from './Part'
import { Rows } from './Rows'

/** What was written, by which commands, where, and what was shipped. */
export function Code({ stats, said }: { stats: Stats; said: string }) {
  const { totals, code, slots } = stats
  const { all } = totals
  const names = slots.map((slot) => slot.name)
  const card = (title: string, of: Named[], span = 4) => (
    <Card title={title} span={span} of={said}>
      <Rows of={of} />
    </Card>
  )
  return (
    <Part id="code" name="Code">
      <div className="s-grid">
        <Card title="Code written" span={6} of={said}>
          <Keys
            of={[
              ['Lines added', short(all.added)],
              ['Replaced', all.removed, `${totals.unsaid} edits do not say`],
              ['Files changed', all.files],
              ['New files', all.new_files],
              ['Changed files', all.files - all.new_files],
              ['Edits', totals.edits],
            ]}
          />
        </Card>
        <Card title="The work mix" span={6} of={said}>
          <Keys
            of={[
              ['Test runs', all.test_runs],
              ['Builds', totals.builds],
              ['Git commands', totals.git],
              ['Helper agents', totals.helpers],
              ['MCP calls', totals.mcp],
              ['Web calls', totals.web],
            ]}
          />
        </Card>
        {card('Languages', code.languages)}
        {card('Commands', code.commands)}
        {card('Hottest files', code.files)}
        <Card title="Code churn, added against replaced" span={8} of={said}>
          <Columns
            names={names}
            series={[
              { name: 'added', colour: BLUE, values: slots.map((slot) => slot.added) },
              { name: 'replaced', colour: YELLOW, values: slots.map((slot) => slot.removed), isDown: true },
            ]}
          />
        </Card>
        <ChurnRatio stats={stats} said={said} />
        <Shipped stats={stats} said={said} />
        {card('Projects', code.branches, 3)}
        {card('Where the work happened', code.folders, 3)}
        <Tokens stats={stats} said={said} />
      </div>
    </Part>
  )
}

function ChurnRatio({ stats, said }: { stats: Stats; said: string }) {
  const { size } = useSize()
  const { totals, code } = stats
  const { all } = totals
  return (
    <Card title="Churn ratio" of={said}>
      <span className="s-num">{percent(all.churn)}</span>
      <span className="s-lane s-ground" style={{ height: 14 }}>
        <i style={{ width: `${Math.max((all.churn ?? 0) * 100, 1)}%`, background: GREEN }} />
      </span>
      <Keys
        of={[
          ['Work undone', all.undone],
          ['Thrashed files', totals.thrashed],
          ['Tokens a line', tokens(size, all.a_line)],
          ['Test runs, 100 lines', fixed(each(all.test_runs * 100, all.added))],
          [
            'Repeated most',
            code.repeated ? `${code.repeated.n}×` : NONE,
            code.repeated ? <span title={code.repeated.whole}>{code.repeated.name}</span> : undefined,
          ],
          ['Longest quiet', spell(totals.quiet_secs)],
        ]}
      />
    </Card>
  )
}

function Shipped({ stats, said }: { stats: Stats; said: string }) {
  const { size } = useSize()
  const { totals, code } = stats
  return (
    <Card title="Shipped" span={6} of={said}>
      <Keys
        of={[
          ['Commits', totals.shipped.commits],
          ['Pushes', totals.shipped.pushes],
          ['Opened', totals.shipped.opened],
          ['Merged', totals.shipped.merged],
          ['Lines landed', short(totals.landed)],
          ['Tokens a merge', tokens(size, totals.a_merge)],
        ]}
      />
      <Grid
        head={['Product', 'Main line', 'Commits', 'Lines', 'Churn']}
        left={[1]}
        lines={code.landed.map((one) => ({
          key: `${one.name} ${one.line}`,
          cells: [one.name, one.line, one.commits, `+${whole(one.added)} −${whole(one.removed)}`, percent(one.churn)],
        }))}
      />
    </Card>
  )
}

function Tokens({ stats, said }: { stats: Stats; said: string }) {
  const { size } = useSize()
  const { totals } = stats
  return (
    <Card title="Thinking tokens · tool calls · output tokens" span={12} of={said}>
      <Keys
        of={[
          ['Thinking tokens', tokens(size, totals.thinking)],
          ['Tool calls', totals.calls],
          ['Output tokens', tokens(size, totals.all.written)],
        ]}
      />
    </Card>
  )
}
