import type { Token } from '../generated/Token'
import { Card } from './Card'

const LEFT = 170
const WIDE = 8
const ROW = 38
const CHARS = 100
const TEXT = 'Tokens are pieces of text. A model reads and writes in them, and each provider cuts them differently.'
const END = LEFT + CHARS * WIDE

/** The size of a token: the same text, cut into the tokens of each model. */
export function Bricks({ of, held }: { of: Token[]; held: string }) {
  return (
    <Card title="The size of a token · the same text, cut by each model" span={12} of={held}>
      <div className="s-scroll">
        <svg className="s-bricks" viewBox={`0 0 1180 ${52 + of.length * ROW}`} role="img" aria-label="The same 100 characters of text, cut into the tokens of each model">
          <text className="s-text" x={LEFT} y="20" textLength={CHARS * WIDE} lengthAdjust="spacingAndGlyphs">
            {TEXT.slice(0, CHARS).padEnd(CHARS, '.')}
          </text>
          <line x1={LEFT} y1="32" x2={END} y2="32" stroke="#B9C8F7" />
          {Array.from({ length: 11 }, (_, at) => (
            <line key={at} x1={LEFT + at * 10 * WIDE} y1="28" x2={LEFT + at * 10 * WIDE} y2="36" stroke="#B9C8F7" />
          ))}
          <text x={END + 14} y="24">
            100 characters
          </text>
          {of.map((token, place) => (
            <Cut key={token.name} token={token} y={52 + place * ROW} />
          ))}
        </svg>
      </div>
    </Card>
  )
}

function Cut({ token, y }: { token: Token; y: number }) {
  const { chars } = token
  const bricks = chars === null ? 0 : Math.ceil(CHARS / chars - 1e-6)
  return (
    <g>
      <rect x="0" y={y + 4} width="10" height="10" rx="3" fill={token.colour} />
      <text className="s-model" x="18" y={y + 14}>
        {token.name}
      </text>
      {chars === null ? (
        <>
          <rect x={LEFT + 1} y={y + 0.5} width={CHARS * WIDE - 2} height="18" rx="4" fill="none" stroke="#B9C8F7" strokeOpacity="0.6" strokeDasharray="4 4" />
          <text className="s-few" x={END + 14} y={y + 14}>
            too few replies
            <title>{`${token.replies} replies of plain text; ${token.least} are needed`}</title>
          </text>
        </>
      ) : (
        <>
          {Array.from({ length: bricks }, (_, at) => (
            <rect
              key={at}
              x={LEFT + at * chars * WIDE + 1}
              y={y}
              width={Math.max(Math.min(chars, CHARS - at * chars) * WIDE - 2, 1)}
              height="19"
              rx="4"
              fill={token.colour}
            />
          ))}
          <text className="s-many" x={END + 14} y={y + 14}>
            <tspan fontWeight="700">
              {token.is_about && 'about '}
              {Math.round(CHARS / chars)}
            </tspan>{' '}
            tokens
            <title>{`${chars.toFixed(2)} characters in a token, measured on ${token.replies.toLocaleString('en')} replies of plain text`}</title>
          </text>
        </>
      )}
      {token.is_one && (
        <>
          <rect x={END + 106} y={y - 1} width="92" height="21" rx="10.5" fill="none" stroke="#ffffff" strokeOpacity="0.8" />
          <text x={END + 152} y={y + 14} textAnchor="middle">
            the one size
          </text>
        </>
      )}
    </g>
  )
}
