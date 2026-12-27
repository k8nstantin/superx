import type { Today } from '../generated/Today'
import { AdviceSection } from './AdviceSection'
import { ArenaSection } from './ArenaSection'
import { ConsumptionSection } from './ConsumptionSection'
import { ContextsSection } from './ContextsSection'
import { Ended } from './Ended'
import { FlowSection } from './FlowSection'
import { NowRow } from './NowRow'
import { OperatorSection } from './OperatorSection'
import { QualitySection } from './QualitySection'
import { TasksSection } from './TasksSection'
import { ValueSection } from './ValueSection'
import { YouSection } from './YouSection'

/**
 * The page Today: the entrance, six pictures that are each a door; and under
 * it, until the pages Sessions and Long view are built, the sections that
 * move there.
 */
export function TodayPage({ page }: { page: Today }) {
  return (
    <>
      <NowRow running={page.running} boxes={page.boxes} />
      <ArenaSection arena={page.arena} quality={page.quality} />
      <div className="two">
        <ValueSection value={page.value} />
        <YouSection you={page.you} />
      </div>
      <FlowSection flow={page.flow} />
      <Ended ended={page.running.ended} />
      <TasksSection table={page.table} notKnown={page.not_known} />
      <ContextsSection contexts={page.contexts} />
      <AdviceSection advice={page.advice} />
      <QualitySection quality={page.quality} />
      <OperatorSection operator={page.operator} />
      <ConsumptionSection consumption={page.consumption} />
    </>
  )
}
