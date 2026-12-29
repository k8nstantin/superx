import { useCallback, useEffect, useState } from 'react'

/** A choice that is kept in the page's address under `name`, so that it is there again when the page is; and how to change it. */
export function useInAddress(name: string): [string | null, (next: string) => void] {
  const read = useCallback(() => new URLSearchParams(window.location.search).get(name), [name])
  const [chosen, setChosen] = useState<string | null>(read)
  useEffect(() => {
    const back = () => setChosen(read())
    window.addEventListener('popstate', back)
    return () => window.removeEventListener('popstate', back)
  }, [read])
  const choose = useCallback(
    (next: string) => {
      const address = new URL(window.location.href)
      if (next === '') address.searchParams.delete(name)
      else address.searchParams.set(name, next)
      window.history.replaceState(null, '', address)
      setChosen(next === '' ? null : next)
    },
    [name],
  )
  return [chosen, choose]
}
