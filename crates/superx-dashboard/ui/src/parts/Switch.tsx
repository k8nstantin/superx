type Props = {
  name: string
  of: string[]
  chosen: number
  choose: (place: number) => void
  /** Why a choice cannot be made, by its place; and what each says of itself. */
  closed?: (string | null)[]
  title?: string
}

/** One of several, chosen by a click. */
export function Switch({ name, of, chosen, choose, closed, title }: Props) {
  return (
    <div className="switch" role="group" aria-label={name} title={title}>
      {of.map((one, place) => (
        <button
          key={one}
          type="button"
          aria-pressed={place === chosen}
          disabled={(closed?.[place] ?? null) !== null}
          title={closed?.[place] ?? undefined}
          onClick={() => choose(place)}
        >
          {one}
        </button>
      ))}
    </div>
  )
}
