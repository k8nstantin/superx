import { BLUE, short } from './draw'

type Props = { rows: string[]; columns: string[]; values: number[][]; what: string }

/** A cell for each row and column, the brighter the more. */
export function Heat({ rows, columns, values, what }: Props) {
  const most = Math.max(...values.flat(), 1)
  const wide = 600 / columns.length
  return (
    <svg viewBox={`0 0 640 ${rows.length * 24 + 22}`} width="100%" role="img" aria-label={`${what} by day of the week and hour`}>
      {rows.map((row, down) => (
        <g key={row}>
          <text x="0" y={down * 24 + 16}>
            {row}
          </text>
          {columns.map((column, across) => {
            const value = values[down]?.[across] ?? 0
            return (
              <rect
                key={column}
                x={40 + across * wide}
                y={down * 24 + 2}
                width={wide - 2}
                height="20"
                rx="3"
                fill={value > 0 ? BLUE : '#1a3190'}
                fillOpacity={value > 0 ? 0.18 + 0.82 * Math.sqrt(value / most) : 1}
              >
                <title>{`${row} ${column}: ${short(value)} ${what}`}</title>
              </rect>
            )
          })}
        </g>
      ))}
      {columns.map(
        (column, across) =>
          across % 3 === 0 && (
            <text key={column} x={40 + (across + 0.5) * wide} y={rows.length * 24 + 17} textAnchor="middle">
              {column}
            </text>
          ),
      )}
    </svg>
  )
}
