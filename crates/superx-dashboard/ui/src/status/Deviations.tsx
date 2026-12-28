import type { Stats } from '../generated/Stats'
import { Card } from './Card'
import { fixed, YELLOW } from './draw'
import { Coloured, Grid } from './Grid'
import { Keys } from './Keys'
import { Part } from './Part'

const last = (path: string) => path.split('/').pop() ?? path

/** What went another way than it should have. */
export function Deviations({ stats, said }: { stats: Stats; said: string }) {
  const { totals, deviations, exposure } = stats
  const { all } = totals
  return (
    <Part id="deviations" name="Deviations">
      <div className="s-grid">
        <Card title="Rules" span={6} of={said}>
          <Keys
            of={[
              ['Pull requests gated', deviations.gated],
              ['Opened ungated', <span style={{ color: YELLOW }}>{deviations.ungated}</span>],
              ['Bright line', deviations.guarded, 'writes to guarded files'],
              ['Refused · stopped', `${totals.denials} · ${totals.stepped_in}`],
            ]}
          />
        </Card>
        <Card title="One artifact, several copies" span={6} of={said}>
          <Grid
            head={['The same text in', 'Files']}
            lines={deviations.copies.map((files) => ({
              key: files.join(' '),
              cells: [<span title={files.join('\n')}>{files.map(last).join(' · ')}</span>, files.length],
            }))}
          />
        </Card>
        <Card title="Focus between your turns" span={6} of={said}>
          <Grid
            head={['Session', 'Model', 'Windows', 'Typical streams', 'Worst', 'Branches opened']}
            left={[1]}
            lines={deviations.focus.map((one) => ({
              key: one.who.opens,
              opens: one.who.opens,
              cells: [
                one.who.name,
                <Coloured colour={one.colour}>{one.model}</Coloured>,
                one.windows,
                one.middle,
                one.most,
                one.branches,
              ],
            }))}
          />
        </Card>
        <Card title="What went wrong" span={6} of={said}>
          <Keys
            of={[
              ['Tool failures', all.fails],
              ['Failure rate', totals.fail_share === null ? '—' : `${fixed(totals.fail_share * 100)}%`],
              ['Compile errors', totals.compile_errors],
              ['Tests failed', all.failed_tests],
              ['Interrupted', totals.interrupted],
              ['Compactions', totals.emptied],
              ['Work undone', all.undone],
              ['Thrashed files', totals.thrashed],
              ['Secrets sent', exposure.secrets],
              ['Outside reads', exposure.outside],
              ['Unasked rewrites', totals.own_lines],
              ['Circling', deviations.circling],
            ]}
          />
        </Card>
      </div>
    </Part>
  )
}
