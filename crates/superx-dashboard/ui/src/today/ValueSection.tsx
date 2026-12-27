import type { Value } from '../generated/Value'
import type { Worth } from '../generated/Worth'
import { ValueChart } from '../charts/ValueChart'
import { AsTable } from '../parts/AsTable'
import { Drawn, Kinds } from '../parts/Legend'
import { address } from '../parts/Opens'
import { Section } from '../parts/Section'
import { figure, useSize, type Size } from '../size'

/** How long the longer of the two bars is. */
const LONG = 210

function chosen(size: Size, worth: Worth): Worth {
  return size === 'one' && worth.one ? worth.one : worth
}

/** Is the work worth the tokens: the lines that stayed for a million tokens, and thirty days of both. */
export function ValueSection({ value }: { value: Value }) {
  const { size } = useSize()
  const [now, usual] = [chosen(size, value.now), chosen(size, value.usual)]
  const longest = Math.max(now.n ?? 0, usual.n ?? 0) || 1
  const marks = (
    <div className="legend">
      <Kinds kinds={value.legend} />
      {value.days.some((day) => day.is_cut) && (
        <Drawn word="taller than drawn">
          <svg width="12" height="16" viewBox="0 0 12 16" aria-hidden="true">
            <rect x="1" y="1" width="10" height="14" rx="2" fill="#fff" fillOpacity="0.72" />
            <path d="M-1 8l14 -4M-1 12l14 -4" stroke="#10267A" strokeWidth="2" fill="none" />
          </svg>
        </Drawn>
      )}
      {value.days.some((day) => day.is_out) && (
        <Drawn word="more taken out than added">
          <svg width="14" height="12" viewBox="0 0 14 12" aria-hidden="true">
            <path d="M1 2h12l-6 8Z" fill="none" stroke="#B9C8F7" strokeWidth="1.4" strokeLinejoin="round" />
          </svg>
        </Drawn>
      )}
    </div>
  )
  return (
    <Section title="Is the work worth the tokens · 30 days" more={value.opens} right={marks}>
      <div className="worth" title={`${now.whole}; ${usual.whole}.\n${value.hover}`}>
        <div>
          <span className={now.n === null ? 'big none' : 'big'}>{now.said}</span>
          <span className="small">lines stayed for 1M tokens · today</span>
        </div>
        <svg width={LONG + 130} height="46" viewBox={`0 0 ${LONG + 130} 46`} role="img" aria-label={`${now.whole}; ${usual.whole}`}>
          <Bar worth={now} y={4} longest={longest} word="today" isNow />
          <Bar worth={usual} y={27} longest={longest} word={`usual · ${usual.said}`} />
        </svg>
      </div>
      <ValueChart days={value.days} size={size} opens={address(value.opens)} />
      <AsTable
        head={['Day', 'Lines', 'Tokens written']}
        rows={value.days.map((day) => [day.when, day.lines_said, figure(size, day.written).short])}
      />
    </Section>
  )
}

function Bar({ worth, y, longest, word, isNow }: { worth: Worth; y: number; longest: number; word: string; isNow?: boolean }) {
  const long = ((worth.n ?? 0) / longest) * LONG
  return (
    <>
      {long > 0 && <rect x="0" y={y} width={long} height="13" rx="3" fill="#fff" fillOpacity={isNow ? 1 : 0.5} className={isNow ? 'glow' : undefined} />}
      <text x={long + 8} y={y + 11} className="beside">
        {word}
      </text>
    </>
  )
}
