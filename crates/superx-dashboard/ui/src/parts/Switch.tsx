type Props = { name: string; of: string[]; chosen: number; choose: (place: number) => void }

/** One of several, chosen by a click. */
export function Switch({ name, of, chosen, choose }: Props) {
  return (
    <div className="switch" role="group" aria-label={name}>
      {of.map((one, place) => (
        <button key={one} type="button" aria-pressed={place === chosen} onClick={() => choose(place)}>
          {one}
        </button>
      ))}
    </div>
  )
}
