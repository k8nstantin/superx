import type { Runs } from '../generated/Runs'
import type { Stats } from '../generated/Stats'
import { useSize } from '../size'
import { Card } from './Card'
import { GREEN, GREY, NONE, RED, short, tokens } from './draw'
import { Grid } from './Grid'
import { Keys } from './Keys'
import { Part } from './Part'
import { Rows } from './Rows'

const state = (runs: Runs['runs']): [colour: string, word: string] => {
  if (runs === null) return [GREY, 'Not known']
  return runs ? [GREEN, 'Running'] : [RED, 'Not running']
}

/** The programs, and what is held. */
export function Systems({ stats }: { stats: Stats }) {
  const { size } = useSize()
  const { systems, history } = stats
  const all = `since ${history.since}`
  return (
    <Part id="systems" name="Systems">
      <div className="s-grid">
        <Card title="Programs" span={12} of="now">
          <Grid
            head={['Program', 'What it does', 'State', 'Port']}
            left={[1, 2]}
            lines={systems.programs.map((one) => {
              const [colour, word] = state(one.runs)
              return {
                key: one.name,
                cells: [
                  <b>{one.name}</b>,
                  one.does,
                  <>
                    <span style={{ color: colour }}>●</span> {word}
                  </>,
                  one.port ?? NONE,
                ],
              }
            })}
          />
        </Card>
        <Card title="Counts" span={12} of={all}>
          <Keys
            of={[
              ['Agents', systems.agents],
              ['Sessions', systems.sessions],
              ['Rows captured', short(systems.rows)],
              ['Message rows', short(systems.messages)],
              ['Tokens written', tokens(size, systems.written)],
              ['Rows this hour', short(systems.last_hour)],
            ]}
          />
        </Card>
        <Card title="What capture spends itself on" of={all}>
          <Rows of={systems.kinds} />
        </Card>
        <Card title="Message roles" of={all}>
          <Rows of={systems.roles} />
        </Card>
        <Card title="What the database holds" of={all}>
          <Rows of={systems.tables} />
        </Card>
      </div>
    </Part>
  )
}
