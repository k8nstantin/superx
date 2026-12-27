import type { Box } from '../generated/Box'
import { Light } from '../parts/Light'
import { Opens } from '../parts/Opens'

type Props = {
  boxes: Box[]
  /** How many of the row's four places they take. */
  places: number
}

/** The eight lights, each one thing that can need a look; a click opens what it is about. */
export function Lights({ boxes, places }: Props) {
  const style = { gridColumn: `span ${places}`, gridTemplateColumns: `repeat(${2 * places}, minmax(0, 1fr))` }
  return (
    <section className="card lights" style={style} aria-label="What can need a look">
      {boxes.map((box) => (
        <Opens key={box.name} door={box.opens} className="light" title={box.line}>
          <Light tone={box.tone} />
          <span>
            <span className="small">{box.name}</span>
            <b>{box.word}</b>
          </span>
        </Opens>
      ))}
    </section>
  )
}
