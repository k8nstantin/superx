import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './App'
import './look.css'
import { SessionPage } from './session/SessionPage'
import { SessionsPage } from './sessions/SessionsPage'
import { StatusPage } from './status/StatusPage'

/** The address of a session's conversation: `/session/AGENT/KEY/talk`. */
const TALK = /^\/session\/([^/]+\/[^/]+)\/talk$/

/** The page at the address the browser is at. */
function Page() {
  const path = window.location.pathname
  const session = TALK.exec(path)?.[1]
  if (session !== undefined) return <SessionPage session={session} />
  if (path === '/sessions') return <SessionsPage />
  // Today stays at its own address until each of its sections has moved to its own page.
  return path === '/today' ? <App /> : <StatusPage />
}

const root = document.getElementById('root')
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Page />
    </StrictMode>,
  )
}
