type Props = {
  name: string
  of: string[]
  chosen: number
  choose: (place: number) => void
  /** The place of a choice that cannot be made. */
  closed?: number | null
  title?: string
}

/** One of several, chosen by a click, as pills in a row. */
export function Seg({ name, of, chosen, choose, closed, title }: Props) {
  return (
    <span className="s-seg" role="group" aria-label={name} title={title}>
      {of.map((one, place) => (
        <button
          key={one}
          type="button"
          aria-pressed={place === chosen}
          disabled={place === closed}
          onClick={() => choose(place)}
        >
          {one}
        </button>
      ))}
    </span>
  )
}
