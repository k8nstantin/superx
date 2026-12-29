/** What each colour of a picture means. */
export function Colours({ of }: { of: [colour: string, name: string][] }) {
  return (
    <div className="s-colours">
      {of.map(([colour, name]) => (
        <span key={name}>
          <i style={{ background: colour }} />
          {name}
        </span>
      ))}
    </div>
  )
}
