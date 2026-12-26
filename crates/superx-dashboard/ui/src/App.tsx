import type { Today as Page } from './generated/Today'
import { TodayPage } from './today/TodayPage'
import { usePage } from './usePage'

/** The page and what stands above it. */
export function App() {
  const { page, firstRead, failed } = usePage<Page>('/api/today')
  return (
    <>
      <header className="top">
        <span className="name">SuperX</span>
        <nav>
          <a href="/" aria-current="page">
            Today
          </a>
        </nav>
        {page && <span className="asof">Last 24 hours, as of {page.as_of}</span>}
      </header>
      <main>
        {failed !== null && (
          <p className="old" role="status">
            {failed} {page && `These numbers are of ${page.as_of}.`}
          </p>
        )}
        {page ? <TodayPage page={page} /> : firstRead !== null && <Reading far={firstRead} />}
      </main>
    </>
  )
}

/** While the first read goes on: how far it is. */
function Reading({ far }: { far: number }) {
  return (
    <div className="card reading" role="status">
      <h2>Reading the last 30 days</h2>
      <progress max={1} value={far} />
    </div>
  )
}
