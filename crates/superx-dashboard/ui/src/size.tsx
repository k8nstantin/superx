import { createContext, useContext, useState, type ReactNode } from 'react'
import type { Amount } from './generated/Amount'
import type { Twice } from './generated/Twice'

/** Which of the two numbers of tokens is the figure: as the agents counted them, or in one size. */
export type Size = 'counted' | 'one'

/** The name of the switch in the page's address. */
const KEY = 'size'

type Held = { size: Size; choose: (size: Size) => void }

const Chosen = createContext<Held>({ size: 'counted', choose: () => undefined })

function inAddress(): Size {
  return new URLSearchParams(window.location.search).get(KEY) === 'one' ? 'one' : 'counted'
}

/** Holds the switch for everything under it, and keeps it in the address. */
export function SizeHolder({ children }: { children: ReactNode }) {
  const [size, setSize] = useState<Size>(inAddress)
  const choose = (next: Size) => {
    const address = new URL(window.location.href)
    if (next === 'one') address.searchParams.set(KEY, 'one')
    else address.searchParams.delete(KEY)
    window.history.replaceState(null, '', address)
    setSize(next)
  }
  return <Chosen.Provider value={{ size, choose }}>{children}</Chosen.Provider>
}

/** The switch as it stands. */
export function useSize(): Held {
  return useContext(Chosen)
}

/** Of an amount of tokens, the one that is the figure; what is no number of tokens has one alone. */
export function figure(size: Size, of: Amount): Amount {
  return size === 'one' && of.one ? of.one : of
}

/** Of an amount of tokens, the one that is not the figure. */
export function other(size: Size, of: Amount): Amount | null {
  return size === 'one' && of.one ? of : of.one
}

/** A sentence with numbers of tokens in it, in the size that is chosen. */
export function sentence(size: Size, of: Twice): string {
  return size === 'one' && of.one !== null ? of.one : of.counted
}
