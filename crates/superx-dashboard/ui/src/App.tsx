import type { Today as Page } from './generated/Today'
import { Light } from './parts/Light'
import { Switch } from './parts/Switch'
import { SizeHolder, useSize } from './size'
import { TodayPage } from './today/TodayPage'
import { usePage } from './usePage'

/** The pages; those whose step is not built yet are named and lead nowhere. */
const PAGES = [
  { name: 'Today', to: '/today' },
  { name: 'Sessions', to: '/sessions' },
  { name: 'Long view', to: null },
  { name: 'System', to: null },
]

/** The page and what stands above it. */
export function App() {
  const { page, firstRead, failed } = usePage<Page>('/api/today')
  return (
    <SizeHolder>
      <header className="top">
        <span className="name">SuperX</span>
        <nav>
          {PAGES.map((one) =>
            one.to === null ? (
              <span key={one.name} className="later" title="This page is not built yet">
                {one.name}
              </span>
            ) : (
              <a key={one.name} href={one.to} aria-current={one.name === 'Today' ? 'page' : undefined}>
                {one.name}
              </a>
            ),
          )}
        </nav>
        {page && <Above page={page} />}
      </header>
      <main>
        {failed !== null && (
          <p className="old" role="status">
            {failed} {page && `These numbers are of ${page.as_of}.`}
          </p>
        )}
        {page ? <TodayPage page={page} /> : firstRead !== null && <Reading far={firstRead} />}
      </main>
    </SizeHolder>
  )
}

/** How many lights have each tone, the switch of the two sizes, and the moment the numbers are of. */
function Above({ page }: { page: Page }) {
  const { size, choose } = useSize()
  const { is_known, said } = page.one_size
  return (
    <>
      <span className="counts">
        {page.counts.map((count) => (
          <span key={count.tone}>
            <Light tone={count.tone} size={16} />
            <b>{count.n}</b>
          </span>
        ))}
      </span>
      <Switch
        name="How tokens are counted"
        of={['As counted', 'In one size']}
        chosen={size === 'one' && is_known ? 1 : 0}
        choose={(place) => choose(place === 1 ? 'one' : 'counted')}
        closed={[null, is_known ? null : said]}
        title={said}
      />
      <span className="asof">Last 24 hours, as of {page.as_of}</span>
    </>
  )
}

/** While the first read goes on: how far it is. */
function Reading({ far }: { far: number }) {
  return (
    <div className="card reading" role="status">
      <h2>Reading what was captured</h2>
      <progress max={1} value={far} />
    </div>
  )
}
