/** While the first read goes on: how far it is. */
export function Reading({ far }: { far: number }) {
  return (
    <section className="s-now s-reading" role="status">
      <h2>Reading what was captured</h2>
      <progress max={1} value={far} />
    </section>
  )
}
