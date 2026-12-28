import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './App'
import './look.css'
import { StatusPage } from './status/StatusPage'

const root = document.getElementById('root')
if (root) {
  // Today stays at its own address until each of its sections has moved to its own page.
  const isToday = window.location.pathname === '/today'
  createRoot(root).render(<StrictMode>{isToday ? <App /> : <StatusPage />}</StrictMode>)
}
