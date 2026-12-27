import { useState } from 'react'
import type { Branch } from '../generated/Branch'
import type { Row } from '../generated/Row'
import { Stack } from '../charts/Stack'
import { Num } from '../parts/Num'
import { Opener } from '../parts/Opener'
import { Said } from '../parts/Said'
import { Sign, StateDot } from '../parts/Sign'

/** One task; opened, its branches under it. */
export function TaskRow({ task, most }: { task: Row; most: number }) {
  const [isOpen, setOpen] = useState(false)
  return (
    <>
      <tr>
        <th scope="row">
          <Opener isOpen={isOpen} toggle={() => setOpen(!isOpen)}>
            {task.key}
            {task.title && <span className="small block">{task.title}</span>}
          </Opener>
        </th>
        <td>
          <b>{task.stage}</b>
          <span className="small block">{task.since}</span>
        </td>
        <td>
          {task.state ? <StateDot state={task.state} /> : <span className="muted">Nobody</span>}
          <span className="block">{task.minds}</span>
          <span className="small block">{task.does}</span>
        </td>
        <td>
          <b>
            <Num of={task.written} />
          </b>{' '}
          <span className="small">
            <Said of={task.today} />
          </span>
          <Stack parts={task.parts} of={most} width={170} height={10} whole={task.written.whole} />
        </td>
        <td>
          <span className="checked">
            <Sign tone={task.checked} />
            {task.checked_said}
          </span>
        </td>
        <td className="right">
          <b>{task.stayed}</b>
          <span className="small block">{task.lines}</span>
        </td>
      </tr>
      {isOpen && task.branches.map((branch) => <BranchRow key={branch.name} branch={branch} />)}
    </>
  )
}

/** One branch of a task; opened, its sessions under it. */
function BranchRow({ branch }: { branch: Branch }) {
  const [isOpen, setOpen] = useState(false)
  return (
    <>
      <tr className="inner">
        <th scope="row" className="second">
          <Opener isOpen={isOpen} toggle={() => setOpen(!isOpen)}>
            {branch.name}
          </Opener>
        </th>
        <Cells of={branch} />
      </tr>
      {isOpen &&
        branch.sessions.map((session) => (
          <tr key={session.name} className="inner">
            <th scope="row" className="third">
              {session.name}
            </th>
            <Cells of={session} />
          </tr>
        ))}
    </>
  )
}

function Cells({ of }: { of: Branch }) {
  return (
    <>
      <td>{of.does}</td>
      <td>
        {of.state && <StateDot state={of.state} />} <span className="small">{of.minds}</span>
      </td>
      <td>
        <Said of={of.tokens} />
      </td>
      <td className="small">{of.thinking}</td>
      <td className="right">{of.replies}</td>
    </>
  )
}
