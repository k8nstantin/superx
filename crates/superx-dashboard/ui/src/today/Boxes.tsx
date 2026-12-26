import type { Box } from '../generated/Box'
import { Sign } from '../parts/Sign'

/** The eight boxes, each one thing that can need a look. */
export function Boxes({ boxes }: { boxes: Box[] }) {
  return (
    <div className="boxes">
      {boxes.map((box) => (
        <div key={box.name} className={`box ${box.tone}`}>
          <span className="muted">{box.name}</span>
          <span className="word">
            <Sign tone={box.tone} />
            {box.word}
          </span>
          <span className="small">{box.line}</span>
        </div>
      ))}
    </div>
  )
}
