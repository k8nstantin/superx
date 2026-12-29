import type { Comparison as Of } from '../generated/Comparison'
import type { Token } from '../generated/Token'
import { useSize } from '../size'
import { Bricks } from './Bricks'
import { Card } from './Card'
import { Colours } from './Colours'
import { BLUE, each, fixed, GREEN, GREY, NONE, percent, RED, short } from './draw'
import { Coloured, Grid } from './Grid'
import { Keys } from './Keys'
import { Joined, Lean, Ranked } from './Marks'
import { measured, ranked, type Measured } from './measures'
import { Part } from './Part'

/** Model against model: what each wrote, and what of it is still there. */
export function Comparison({ of, tokens, held }: { of: Of; tokens: Token[]; held: string }) {
  const { size } = useSize()
  const all = of.models.filter((model) => model.is_enough).map((model) => measured(model, size))
  return (
    <Part id="comparison" name="Model comparison">
      {of.not_judged.length > 0 && (
        <p className="s-said" role="status">
          Still reading what stands of {of.not_judged.join(', ')}: not counted here yet.
        </p>
      )}
      {all.length > 0 && <Pictures of={of} all={all} held={held} />}
      <Bricks of={tokens} held={held} />
    </Part>
  )
}

function Pictures({ of, all, held }: { of: Of; all: Measured[]; held: string }) {
  const names = of.models.filter((model) => !model.is_enough).map((model) => model.name)
  return (
    <div className="s-grid">
      <Card title="Which model to reach for" span={12} of={held}>
        <Reach all={all} />
      </Card>
      <Card title="Everything it wrote, and where it ended up" span={7} of={held}>
        <Fates all={all} />
      </Card>
      <Card title="Lean against good" span={5} of={held}>
        <Lean of={all} />
      </Card>
      <Rankings all={all} held={held} />
      <Card title="Tokens for a line, before and after rework" span={6} of={held}>
        <Joined
          names={['as written', 'after rework']}
          of={all.map((one) => ({
            name: one.of.name,
            from: one.as_written,
            to: one.after_rework,
            said: `${fixed(one.as_written, 0)} → ${fixed(one.after_rework, 0)}`,
          }))}
        />
      </Card>
      <Card title="Of what it landed · of its tokens · of your time" span={6} of={held}>
        <Grid
          head={['Model', 'Still there', 'Tokens in kept work', 'Your turns in kept work']}
          lines={all.map((one) => ({
            key: one.of.name,
            cells: [
              <Coloured colour={one.of.colour}>{one.of.name}</Coloured>,
              percent(one.still),
              percent(each(one.of.kept_tokens, one.of.written)),
              percent(each(one.of.kept_turns, one.of.turns)),
            ],
          }))}
        />
      </Card>
      <Card title="Context it carried" span={6} of={held}>
        <Joined
          names={['a typical turn', 'the largest']}
          of={all.map((one) => {
            const [from, to] = [one.sized(one.of.context), one.sized(one.of.context_most)]
            return { name: one.of.name, from, to, said: `${short(from)} · ${short(to)}` }
          })}
        />
      </Card>
      <Card title="Repository by repository" span={6} of={`${held}: lines still there`}>
        <ByProduct of={of} all={all} />
      </Card>
      <Card title="The comparison, in full" span={12} of={held}>
        <InFull all={all} />
        {names.length > 0 && <span className="s-cap">Too little to compare: {names.join(', ')}</span>}
        {of.left_out > 0 && <span className="s-cap">Not counted: {of.left_out} files that could not be read</span>}
      </Card>
      <Card title="Right after the model is switched" span={6} of={held}>
        <Grid
          left={[1]}
          head={['From', 'To', 'Times', `Lines removed in the ${of.after_switch}`]}
          lines={of.switches.map((one) => ({
            key: `${one.from} ${one.to}`,
            cells: [one.from, one.to, one.times, percent(each(one.removed, one.added + one.removed))],
          }))}
        />
      </Card>
    </div>
  )
}

function Reach({ all }: { all: Measured[] }) {
  const [tokens] = ranked(all, (one) => one.lasting, true)
  const [time] = ranked(all, (one) => one.for_a_turn, true)
  const [lasts] = ranked(all, (one) => one.still, true)
  return (
    <Keys
      of={[
        ['For your tokens', tokens?.of.name ?? NONE, tokens && `${short(tokens.lasting)} lines still there for 1M tokens`],
        ['For your time', time?.of.name ?? NONE, time && `${fixed(time.for_a_turn, 0)} lines still there for a turn of yours`],
        ['For what lasts', lasts?.of.name ?? NONE, lasts && `${percent(lasts.still)} still there`],
      ]}
    />
  )
}

function Fates({ all }: { all: Measured[] }) {
  return (
    <>
      {all.map(({ of, still, sized }) => {
        const share = (tokens: number) => `${((tokens * 100) / of.written).toFixed(2)}%`
        const said = `${of.name}: of ${short(sized(of.written))} tokens written, ${short(sized(of.landed_tokens))} went into work that landed, ${short(sized(of.never_landed))} never landed, ${short(sized(of.in_work))} are in work`
        return (
          <div key={of.name} className="s-row" title={said}>
            <span className="s-cut">
              <Coloured colour={of.colour}>{of.name}</Coloured>
            </span>
            <span className="s-lane" style={{ height: 18 }}>
              <i style={{ width: share(of.landed_tokens * still), background: GREEN }} />
              <i style={{ width: share(of.landed_tokens * (1 - still)), background: RED }} />
              <i style={{ width: share(of.never_landed), background: GREY }} />
              <i style={{ width: share(of.in_work), background: BLUE }} />
            </span>
            <b>{percent(still)} kept</b>
          </div>
        )
      })}
      <Colours of={[[GREEN, 'landed, still there'], [RED, 'landed, gone'], [GREY, 'never landed'], [BLUE, 'still in work']]} />
    </>
  )
}

function Rankings({ all, held }: { all: Measured[]; held: string }) {
  return (
    <>
      <Card title="Lasting lines for 1M tokens" span={3} of={held}>
        <Ranked of={all} by={(one) => one.lasting} isMoreBetter said={short} />
      </Card>
      <Card title="Still in the code" span={3} of={held}>
        <Ranked of={all} by={(one) => one.still} isMoreBetter said={percent} />
      </Card>
      <Card title="You put it back on course" span={3} of={held}>
        <Ranked of={all} by={(one) => one.stopped} isMoreBetter={false} said={(n) => `${fixed(n)} of 100`} />
      </Card>
      <Card title="Tokens for a kept line" span={3} of={held}>
        <Ranked of={all} by={(one) => one.for_a_line} isMoreBetter={false} said={(n) => fixed(n, 0)} />
      </Card>
    </>
  )
}

/** The fewest lines that make a share worth saying. */
const LINES = 100

function ByProduct({ of, all }: { of: Of; all: Measured[] }) {
  const shown = (product: string, model: string) =>
    of.products.find((one) => one.product === product && one.model === model && one.landed >= LINES)
  // A repository none of these models landed enough in would be a row of dashes.
  const products = [...new Set(of.products.map((one) => one.product))].filter((product) =>
    all.some((one) => shown(product, one.of.name) !== undefined),
  )
  const share = (product: string, model: string) => {
    const one = shown(product, model)
    if (one === undefined) return NONE
    return <span title={`${one.kept} of ${one.landed} lines`}>{percent(each(one.kept, one.landed))}</span>
  }
  return (
    <Grid
      head={['Repository', ...all.map((one) => one.of.name)]}
      lines={products.map((product) => ({
        key: product,
        cells: [product, ...all.map((one) => share(product, one.of.name))],
      }))}
    />
  )
}

function InFull({ all }: { all: Measured[] }) {
  return (
    <Grid
      head={['Model', 'Tokens', 'Hours', 'Landed', 'Still there', 'Alive for 1M', 'Tokens a kept line', 'Never landed']}
      lines={all.map((one) => ({
        key: one.of.name,
        cells: [
          <Coloured colour={one.of.colour}>{one.of.name}</Coloured>,
          short(one.sized(one.of.written)),
          one.of.worked,
          short(one.of.landed),
          percent(one.still),
          short(one.lasting),
          fixed(one.for_a_line, 0),
          percent(each(one.of.never_landed, one.of.written)),
        ],
      }))}
    />
  )
}
