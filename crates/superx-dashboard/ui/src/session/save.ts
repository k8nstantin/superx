import type { Chunk, Summary } from './exportStream'
import type { Reply, Request } from './exportWorker'

/** The choices of an export, as the address names them. */
export type Choices = {
  include: 'conversation' | 'everything'
  tools: 'full' | 'first' | 'out'
  form: 'txt' | 'md' | 'jsonl'
}

export const FIRST_CHOICES: Choices = { include: 'everything', tools: 'full', form: 'md' }

const NAMES = { txt: 'Plain text', md: 'Markdown', jsonl: 'JSON lines' }
const TYPES = { txt: 'text/plain', md: 'text/markdown', jsonl: 'application/x-ndjson' }

/** Where the last choices are kept; those of before the first choice was everything are not read. */
const KEY = 'superx-dashboard.export.2'

export function lastChoices(): Choices {
  try {
    const kept = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<Choices>
    return { ...FIRST_CHOICES, ...kept }
  } catch {
    return FIRST_CHOICES
  }
}

export function keepChoices(choices: Choices) {
  try {
    localStorage.setItem(KEY, JSON.stringify(choices))
  } catch {
    // Without a place to keep them the next export begins with the first choices.
  }
}

/** `claude_code-01a1309f-20261012-1120.txt` */
export function fileName(session: string, short: string, form: Choices['form']): string {
  const now = new Date()
  const two = (n: number) => String(n).padStart(2, '0')
  const day = `${now.getFullYear()}${two(now.getMonth() + 1)}${two(now.getDate())}`
  return `${session.split('/')[0]}-${short}-${day}-${two(now.getHours())}${two(now.getMinutes())}.${form}`
}

/** `12.3 MB` */
export function bytesSaid(n: number): string {
  if (n < 1000) return `${n} B`
  if (n < 1_000_000) return `${(n / 1000).toFixed(1)} KB`
  return `${(n / 1_000_000).toFixed(1)} MB`
}

/** A file that was picked. The types of the page do not have the browser's save dialog. */
export type Target = { name: string; createWritable: () => Promise<WritableStream<Chunk>> }
type Picker = (asked: {
  suggestedName: string
  id: string
  types: { description: string; accept: Record<string, string[]> }[]
}) => Promise<Target>

const picker = (): Picker | undefined => (window as unknown as { showSaveFilePicker?: Picker }).showSaveFilePicker

/** Asks where to save: the file, `none` when this browser has no such dialog, null when it was closed. */
export async function pick(name: string, form: Choices['form']): Promise<Target | 'none' | null> {
  const ask = picker()
  if (!ask) return 'none'
  try {
    return await ask({
      suggestedName: name,
      id: 'superx-export',
      types: [{ description: NAMES[form], accept: { [TYPES[form]]: [`.${form}`] } }],
    })
  } catch (why) {
    if (why instanceof DOMException && why.name === 'AbortError') return null
    throw why
  }
}

/** The export at `address`, written into `file`, or gathered and handed over as a download. */
export async function save(address: string, file: Target | 'none', name: string, onBytes: (n: number) => void): Promise<Summary> {
  const done = await run({ address, file: file === 'none' ? null : file }, onBytes)
  if (done.file) download(name, done.file)
  return done
}

function run(request: Request, onBytes: (n: number) => void): Promise<Summary & { file?: Blob }> {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL('./exportWorker.ts', import.meta.url), { type: 'module' })
    worker.addEventListener('message', (event: MessageEvent<Reply>) => {
      const reply = event.data
      if (reply.kind === 'bytes') onBytes(reply.bytes)
      else if (reply.kind === 'done') resolve(reply)
      else reject(new Error(reply.why))
    })
    worker.addEventListener('error', (event) => {
      reject(new Error(event.message || 'the export could not start'))
      worker.terminate()
    })
    worker.postMessage(request)
  })
}

function download(name: string, file: Blob) {
  const address = URL.createObjectURL(file)
  const link = document.createElement('a')
  link.href = address
  link.download = name
  link.click()
  window.setTimeout(() => URL.revokeObjectURL(address), 60_000)
}
