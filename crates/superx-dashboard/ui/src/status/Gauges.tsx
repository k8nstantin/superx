import type { Stats } from '../generated/Stats'
import { useSize } from '../size'
import { Dial, type Bow } from './Dial'
import { each, BLUE, GREEN, RED, short, tokens, YELLOW } from './draw'
import { Part } from './Part'

/** Six dials: how the work of the range stands. */
export function Gauges({ stats, said }: { stats: Stats; said: string }) {
  const { size } = useSize()
  const { totals, bands } = stats
  const { all } = totals
  const pass: Bow[] = [
    [bands.pass_bad / 100, RED],
    [bands.pass_ok / 100, YELLOW],
    [1, GREEN],
  ]
  const tests = all.passed + all.failed_tests
  const own = totals.asked_lines + totals.own_lines
  return (
    <Part id="gauges" name="Gauges">
      <div className="s-grid">
        <Dial
          name="Churn"
          share={all.churn}
          bows={[
            [bands.churn_ok / 100, GREEN],
            [bands.churn_bad / 100, YELLOW],
            [1, RED],
          ]}
          line={`${short(all.added)} added · ${short(all.removed)} replaced · ${totals.unsaid} edits do not say`}
          of={said}
        />
        <Dial
          name="On course"
          share={each(totals.asked_lines, own)}
          bows={[
            [bands.directed_bad / 100, RED],
            [bands.directed_ok / 100, YELLOW],
            [1, GREEN],
          ]}
          line={`${totals.asked_lines} lines rewritten because you asked, ${totals.own_lines} not`}
          of={said}
        />
        <Dial name="Tests green" share={each(all.passed, tests)} bows={pass} line={`${short(all.passed)} passed · ${all.failed_tests} failed`} of={said} />
        <Dial
          name="Tools OK"
          share={totals.fail_share === null ? null : 1 - totals.fail_share}
          bows={pass}
          line={`${all.fails} of ${totals.ended} failed`}
          of={said}
        />
        <Dial
          name="Cache hit"
          share={totals.cache_share}
          bows={pass}
          line={`${tokens(size, totals.cached)} of ${tokens(size, totals.read)} read`}
          of={said}
        />
        <Dial
          name="Coverage"
          share={each(totals.active_hours, totals.hours)}
          bows={[[1, BLUE]]}
          line={`${totals.active_hours} hours of ${totals.hours}`}
          of={said}
        />
      </div>
    </Part>
  )
}
