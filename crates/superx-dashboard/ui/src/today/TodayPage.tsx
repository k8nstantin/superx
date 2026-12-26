import type { Today } from '../generated/Today'
import { Sign } from '../parts/Sign'
import { AdviceSection } from './AdviceSection'
import { Boxes } from './Boxes'
import { ConsumptionSection } from './ConsumptionSection'
import { ContextsSection } from './ContextsSection'
import { FlowSection } from './FlowSection'
import { OperatorSection } from './OperatorSection'
import { QualitySection } from './QualitySection'
import { RunningSection } from './RunningSection'
import { TasksSection } from './TasksSection'

/** The page Today: its headline, then its sections in their order. */
export function TodayPage({ page }: { page: Today }) {
  return (
    <>
      <div className="title">
        <h1>Today</h1>
        <div className="headline">
          <Sign tone={page.tone} />
          <span>{page.headline}</span>
        </div>
      </div>
      <RunningSection running={page.running} />
      <Boxes boxes={page.boxes} />
      <FlowSection flow={page.flow} />
      <OperatorSection operator={page.operator} />
      <TasksSection table={page.table} notKnown={page.not_known} />
      <QualitySection quality={page.quality} />
      <ConsumptionSection consumption={page.consumption} />
      <ContextsSection contexts={page.contexts} />
      <AdviceSection advice={page.advice} />
    </>
  )
}
