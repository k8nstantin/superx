// The way of an export's bytes: from the program into a file, kept only when its last line arrived.
// It runs in a worker (exportWorker.ts). Written from the same file of crates/superx-mod-ui/ui/src.

/** A piece of the file as fetch gives it. */
export type Chunk = Uint8Array<ArrayBuffer>

/** How an export ended: the bytes written, and what its last line says it holds. */
export type Summary = { bytes: number; holds: string }

const WHOLE = 'end of export'
const NOT_WHOLE = 'export not whole'
/** The last line is short: so much of the end of the stream holds it. */
const TAIL_CHARS = 4000

/** What the last line says after `begins`; null when it begins otherwise. */
function lastLine(tail: string, begins: string): string | null {
  const last = tail.trimEnd().split('\n').pop() ?? ''
  if (last.startsWith('{')) {
    try {
      const said = (JSON.parse(last) as Record<string, unknown>)[begins]
      return typeof said === 'string' ? said : null
    } catch {
      return null
    }
  }
  const line = last.replace(/^\*\*(.+?)\*\* · /, '$1 · ')
  return line.startsWith(`${begins} · `) ? line.slice(begins.length + 3) : null
}

/**
 * The file at `address`, piped into `sink` as it comes. A stream that fails, or ends without the line
 * that says it is whole, aborts the sink: the file that was picked is then not touched.
 */
export async function streamExport(
  address: string,
  sink: WritableStream<Chunk>,
  onBytes: (bytes: number) => void,
): Promise<Summary> {
  const given = await fetch(address)
  if (!given.ok || !given.body) {
    const said: { error?: string } = await given.json().catch(() => ({}))
    const why = new Error(said.error ?? `the program answered ${given.status}`)
    await sink.abort(why)
    throw why
  }
  let bytes = 0
  let tail = ''
  let holds: string | null = null
  const decoder = new TextDecoder()
  const checked = new TransformStream<Chunk, Chunk>({
    transform(chunk, controller) {
      bytes += chunk.byteLength
      tail = (tail + decoder.decode(chunk, { stream: true })).slice(-TAIL_CHARS)
      onBytes(bytes)
      controller.enqueue(chunk)
    },
    flush(controller) {
      tail += decoder.decode()
      holds = lastLine(tail, WHOLE)
      const why = lastLine(tail, NOT_WHOLE) ?? 'the file ended before its last line'
      if (holds === null) controller.error(new Error(why))
    },
  })
  await given.body.pipeThrough(checked).pipeTo(sink)
  return { bytes, holds: holds ?? '' }
}
