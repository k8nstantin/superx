import { useEffect } from 'react'
import type { Status } from '../generated/Status'
import type { Today } from '../generated/Today'
import { usePage } from '../usePage'
import { Code } from './Code'
import { Comparison } from './Comparison'
import { Deviations } from './Deviations'
import { Fleet } from './Fleet'
import { Front } from './Front'
import { Gauges } from './Gauges'
import { History } from './History'
import { LastDay } from './LastDay'
import { Numbers } from './Numbers'
import { Productivity } from './Productivity'
import { Quality } from './Quality'
import { RunningNow } from './RunningNow'
import { Systems } from './Systems'
import { Tokens } from './Tokens'
import { Warnings } from './Warnings'

/** Every section of the page, in the order of its tabs. */
export function Sections({ page }: { page: Status }) {
  const { page: today, failed } = usePage<Today>('/api/today')
  const { stats, said } = page
  // The browser looked for the place in the address before the sections stood.
  useEffect(() => {
    if (window.location.hash) document.getElementById(window.location.hash.slice(1))?.scrollIntoView()
  }, [])
  return (
    <>
      <LastDay today={today} />
      <Warnings lamps={stats.lamps} />
      <Numbers of={stats.numbers} />
      <RunningNow now={page.now} />
      {failed !== null && (
        <p className="s-said" role="status">
          {failed} {today ? `The pictures are of ${today.as_of}.` : 'The pictures of the models are asked for again.'}
        </p>
      )}
      <Front today={today} worth={stats.worth} />
      <Tokens stats={stats} said={said} used={today?.consumption ?? null} />
      <Gauges stats={stats} said={said} />
      <Code stats={stats} said={said} />
      <Quality stats={stats} said={said} />
      <Deviations stats={stats} said={said} />
      <Fleet stats={stats} said={said} work={today?.table ?? null} />
      <Productivity stats={stats} said={said} />
      <Comparison of={stats.comparison} tokens={stats.tokens} />
      <History history={stats.history} />
      <Systems stats={stats} />
    </>
  )
}
