import { useEffect, useState } from 'react'
import type { Range } from '../generated/Range'
import type { Status } from '../generated/Status'
import { SizeHolder, useSize } from '../size'
import { usePage } from '../usePage'
import { Menu } from './Menu'
import { RunningNow } from './RunningNow'
import { Seg } from './Seg'
import './status.css'

/** The name of the range in the page's address. */
const KEY = 'range'

function inAddress(): string | null {
  return new URLSearchParams(window.location.search).get(KEY)
}

/** The page Status: the menu, the head, and the sections that are built. */
export function StatusPage() {
  const [range, setRange] = useState<string | null>(inAddress)
  useEffect(() => {
    const back = () => setRange(inAddress())
    window.addEventListener('popstate', back)
    return () => window.removeEventListener('popstate', back)
  }, [])
  const asked = range === null ? '/api/status' : `/api/status?${KEY}=${encodeURIComponent(range)}`
  const { page, firstRead, failed } = usePage<Status>(asked)
  const choose = (next: Range) => {
    const address = new URL(window.location.href)
    address.searchParams.set(KEY, next)
    window.history.replaceState(null, '', address)
    setRange(next)
  }
  return (
    <SizeHolder>
      <div className="s-app">
        <Menu page={page} />
        <main className="s-main">
          <Head page={page} chosen={range} choose={choose} />
          {failed !== null && (
            <p className="s-said" role="status">
              {failed} {page && `These numbers are of ${page.as_of}.`}
            </p>
          )}
          {page ? <RunningNow now={page.now} /> : firstRead !== null && <Reading far={firstRead} />}
        </main>
      </div>
    </SizeHolder>
  )
}

type HeadProps = { page: Status | null; chosen: string | null; choose: (range: Range) => void }

/** The title, the moment the numbers are of, the ranges, the two sizes of a token, and the tabs. */
function Head({ page, chosen, choose }: HeadProps) {
  const { size, choose: chooseSize } = useSize()
  return (
    <div className="s-bar">
      <div className="s-top">
        <h1>Status</h1>
        {page && (
          <>
            <span className="s-muted">
              {page.said}, as of {page.as_of}
            </span>
            <span className="s-space" />
            <Seg
              name="Range"
              of={page.ranges}
              chosen={page.ranges.findIndex((one) => one === (chosen ?? page.range))}
              choose={(place) => {
                const next = page.ranges[place]
                if (next !== undefined) choose(next)
              }}
            />
            <Seg
              name="How tokens are counted"
              of={['As counted', 'In one size']}
              chosen={size === 'one' && page.one_size.is_known ? 1 : 0}
              choose={(place) => chooseSize(place === 1 ? 'one' : 'counted')}
              closed={page.one_size.is_known ? null : 1}
              title={page.one_size.said}
            />
          </>
        )}
      </div>
      <nav className="s-tabs" aria-label="Sections">
        <a href="#running" aria-current="true">
          Running now
        </a>
      </nav>
    </div>
  )
}

/** While the first read goes on: how far it is. */
function Reading({ far }: { far: number }) {
  return (
    <section className="s-now s-reading" role="status">
      <h2>Reading what was captured</h2>
      <progress max={1} value={far} />
    </section>
  )
}
