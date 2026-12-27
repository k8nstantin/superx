/** A bar from `top` down to `bottom`, its two upper corners round. */
export function bar(x: number, top: number, width: number, bottom: number, round: number): string {
  const r = Math.min(round, width / 2)
  return `M${x} ${bottom}V${top + r}Q${x} ${top} ${x + r} ${top}H${x + width - r}Q${x + width} ${top} ${x + width} ${top + r}V${bottom}Z`
}

/** A rectangle. */
export function box(x: number, y: number, width: number, height: number): string {
  return `M${x} ${y}h${width}v${height}h${-width}Z`
}

/** The largest of `numbers`, and never 0, so that a length can be a part of it. */
export function largest(numbers: number[]): number {
  return Math.max(...numbers, 0) || 1
}

/** A circle around a point. */
export function circle(x: number, y: number, r: number): string {
  return `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0Z`
}

/** How long the line around a circle is. */
export function around(r: number): number {
  return 2 * Math.PI * r
}
