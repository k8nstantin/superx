/** Something a name stands beside: where it is and how far it reaches. */
export type Named = { x: number; y: number; r: number; name: string }

/** A rectangle: left, top, right, bottom. */
export type Rect = [number, number, number, number]

/** Where a name stands, and the end of the line to it when it stands far from its mark. */
export type Spot = { x: number; y: number; line: [number, number] | null }

/** How wide one letter of a name is, and how tall a name. */
const LETTER = 6.9
const TALL = 18
/** The room around a mark that no name enters. */
const ROOM = 7
/** How far from its mark a name is tried, one after the other. */
const AWAY = [0, 28, 56, 84, 112, 140]
/** A name farther than this from its mark is joined to it by a line. */
const FAR = 20

function meets(a: Rect, b: Rect): boolean {
  return a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

/**
 * A place for each name beside its mark, inside `within`, that crosses no
 * other mark, no name placed before it and nothing of `taken`; where there
 * is none, right of the mark.
 */
export function names(marks: Named[], within: Rect, taken: Rect[]): Spot[] {
  const full: Rect[] = marks.map((one) => [one.x - one.r - ROOM, one.y - one.r - ROOM, one.x + one.r + ROOM, one.y + one.r + ROOM])
  const placed: Rect[] = [...taken]
  return marks.map((one, place) => {
    const wide = one.name.length * LETTER + 6
    const fits = (spot: [number, number]) => {
      const rect: Rect = [spot[0], spot[1], spot[0] + wide, spot[1] + TALL]
      const isInside = rect[0] >= within[0] + 2 && rect[2] <= within[2] - 2 && rect[1] >= within[1] + 2 && rect[3] <= within[3] - 2
      const others = full.filter((_, other) => other !== place)
      return isInside && ![...others, ...placed].some((other) => meets(rect, other))
    }
    const tried = AWAY.flatMap((away) => around(one, one.r + 12 + away, wide))
    const spot = tried.find(fits) ?? tried[0] ?? [one.x, one.y]
    placed.push([spot[0], spot[1], spot[0] + wide, spot[1] + TALL])
    const near: [number, number] = [Math.min(Math.max(one.x, spot[0]), spot[0] + wide), Math.min(Math.max(one.y, spot[1]), spot[1] + TALL)]
    const isFar = Math.hypot(near[0] - one.x, near[1] - one.y) - one.r > FAR
    return { x: spot[0] + 3, y: spot[1] + 13, line: isFar ? near : null }
  })
}

/** The eight places around a mark, `gap` from its middle: beside, above, under, then the corners. */
function around(one: Named, gap: number, wide: number): [number, number][] {
  const { x, y } = one
  const slant = gap * 0.72
  return [
    [x + gap, y - 9],
    [x - gap - wide, y - 9],
    [x - wide / 2, y - gap - TALL],
    [x - wide / 2, y + gap],
    [x + slant, y - slant - TALL],
    [x + slant, y + slant],
    [x - slant - wide, y - slant - TALL],
    [x - slant - wide, y + slant],
  ]
}
