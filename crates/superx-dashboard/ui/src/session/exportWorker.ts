// An export runs here, beside the page's own thread. The file that was picked is given here and written
// here; without one the pieces are gathered and handed back. Written from the same file of
// crates/superx-mod-ui/ui/src.
import { streamExport, type Chunk, type Summary } from './exportStream'

/** What the page asks. */
export type Request = {
  address: string
  /** The file that was picked; null gathers it. */
  file: { createWritable: () => Promise<WritableStream<Chunk>> } | null
}

/** What the worker says. */
export type Reply =
  | { kind: 'bytes'; bytes: number }
  | ({ kind: 'done'; file?: Blob } & Summary)
  | { kind: 'failed'; why: string }

/** Between two words on how far it is: the page draws anew on each. */
const PROGRESS_MS = 250

// The worker's own scope: the page's types do not have it.
const scope = self as unknown as {
  postMessage(reply: Reply): void
  addEventListener(type: 'message', listener: (event: MessageEvent<Request>) => void): void
  close(): void
}

scope.addEventListener('message', (event) => void run(event.data))

async function run({ address, file }: Request) {
  let said = 0
  const onBytes = (bytes: number) => {
    const now = Date.now()
    if (now - said < PROGRESS_MS) return
    said = now
    scope.postMessage({ kind: 'bytes', bytes })
  }
  try {
    if (file) {
      const done = await streamExport(address, await file.createWritable(), onBytes)
      scope.postMessage({ kind: 'done', ...done })
    } else {
      const chunks: Chunk[] = []
      const gather = new WritableStream<Chunk>({ write: (chunk) => void chunks.push(chunk) })
      const done = await streamExport(address, gather, onBytes)
      scope.postMessage({ kind: 'done', ...done, file: new Blob(chunks) })
    }
  } catch (why) {
    scope.postMessage({ kind: 'failed', why: why instanceof Error ? why.message : String(why) })
  } finally {
    scope.close()
  }
}
