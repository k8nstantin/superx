import { useState } from 'react'
import type { Amount } from '../generated/Amount'
import type { Part } from '../generated/Part'
import type { Used } from '../generated/Used'
import { Stack } from '../charts/Stack'
import { Square } from '../parts/Legend'
import { Num } from '../parts/Num'
import { Opener } from '../parts/Opener'

/** The longest bar of each column. */
export type Longest = { time: number; written: number; read: number; cost: number }

/** One row; opened, its second level under it. */
export function UsedRow({ used, longest, isOpenFirst }: { used: Used; longest: Longest; isOpenFirst: boolean }) {
  const [isOpen, setOpen] = useState(isOpenFirst)
  return (
    <>
      <tr>
        <th scope="row">
          <Opener isOpen={isOpen} toggle={() => setOpen(!isOpen)}>
            <Named used={used} />
          </Opener>
        </th>
        <Cells used={used} longest={longest} />
      </tr>
      {isOpen &&
        used.rows.map((inner) => (
          <tr key={inner.name} className="inner">
            <th scope="row" className="second">
              <Named used={inner} />
            </th>
            <Cells used={inner} longest={longest} />
          </tr>
        ))}
    </>
  )
}

function Named({ used }: { used: Used }) {
  return (
    <span className="named">
      {used.colour && <Square colour={used.colour} />}
      {used.name}
    </span>
  )
}

function Cells({ used, longest }: { used: Used; longest: Longest }) {
  return (
    <>
      <Cell amount={used.time} said={used.time_said} parts={used.time_parts} of={longest.time} />
      <Cell amount={used.written} said={used.written_said} parts={used.written_parts} of={longest.written} />
      <Cell amount={used.read} said={used.read_said} parts={used.read_parts} of={longest.read} />
      {used.cost ? (
        <Cell amount={used.cost} said={used.cost_said} parts={used.cost_parts} of={longest.cost} />
      ) : (
        <td className="small">{used.cost_said}</td>
      )}
    </>
  )
}

function Cell({ amount, said, parts, of }: { amount: Amount; said: string; parts: Part[]; of: number }) {
  return (
    <td>
      <b>
        <Num of={amount} />
      </b>{' '}
      <span className="small">{said}</span>
      <Stack parts={parts} of={of} width={150} height={12} whole={amount.whole} />
    </td>
  )
}
