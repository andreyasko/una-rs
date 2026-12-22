import { createSignal, For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Beam } from '../../ui/beam';
import { Orb, type OrbSize, type OrbState } from '../../ui/orb';
import { Busy, Wait } from '../../ui/wait';
import { Specimen, type SpecimenMeta } from '../specimen';

function BeamDemo(): JSX.Element {
    const [on, setOn] = createSignal(true);
    return (
        <Specimen
            id="effects-beam"
            title="Beam"
            description="A light travelling round a block's edge while it works on something that takes over three seconds (the composer waiting for its uploads). Accent colours; a still ring under Reduce motion; paused off screen."
            source="ui/beam.tsx + ui/effects.css"
            tags={['beam', 'loading', 'motion']}
        >
            <div class="ui-specimen-stack">
                <div class="block ui-beam-host ui-effects-card" data-ui="effects-beam-card">
                    <p>Waiting for 2 files to finish uploading…</p>
                    <Beam active={on()} />
                </div>
                <div class="ui-specimen-row">
                    <button type="button" class="button small" data-ui="effects-beam-toggle" aria-pressed={on() ? 'true' : 'false'} onClick={() => setOn(!on())}>
                        {on() ? 'Stop' : 'Start'}
                    </button>
                </div>
            </div>
        </Specimen>
    );
}

const STATES: OrbState[] = ['working', 'composing'];
const SIZES: OrbSize[] = [16, 20, 32];

function OrbDemo(): JSX.Element {
    return (
        <Specimen
            id="effects-orb"
            title="Orb"
            description="A dotted orb beside a status that lasts: someone typing (composing), an agent's run (working). Drawn in the text colour, hidden from screen readers; one still frame under Reduce motion."
            source="ui/orb.tsx + ui/orb-frames.ts"
            tags={['orb', 'status', 'motion']}
        >
            <div class="ui-specimen-stack">
                <For each={STATES}>
                    {(state) => (
                        <div class="ui-specimen-row" data-ui={`effects-orb-${state}`}>
                            <For each={SIZES}>{(size) => <Orb state={state} size={size} />}</For>
                            <span class="muted">{state}</span>
                        </div>
                    )}
                </For>
                <p class="muted ui-effects-line">
                    <Orb state="composing" size={16} />
                    Ana is typing…
                </p>
                <div class="ui-specimen-row">
                    <span class="chip">
                        <Orb state="working" size={16} />
                        Running
                    </span>
                    <span class="chip">Done</span>
                </div>
            </div>
        </Specimen>
    );
}

function WaitDemo(): JSX.Element {
    // Each press mounts a fresh wait, so its one-second pause before the orb can be seen again.
    const [round, setRound] = createSignal(1);
    return (
        <Specimen
            id="effects-wait"
            title="Loading"
            description="The working orb as the app's loading indicator. Wait stands in for a page, pane or section and shows the orb once a second has passed, so quick loads show nothing; Busy goes before words that say something is loading, in a line or a button."
            source="ui/wait.tsx"
            tags={['loading', 'orb', 'wait', 'busy']}
        >
            <div class="ui-specimen-stack">
                <For each={[round()]}>{() => <Wait class="block" ui="effects-wait" />}</For>
                <For each={[round()]}>{() => <Wait part ui="effects-wait-part" />}</For>
                <p class="muted">
                    <Busy>Loading…</Busy>
                </p>
                <div class="ui-specimen-row">
                    <button type="button" class="button small" data-ui="effects-wait-again" onClick={() => setRound(round() + 1)}>
                        Wait again
                    </button>
                    <button type="button" class="button small" aria-disabled="true">
                        <Busy>Loading…</Busy>
                    </button>
                </div>
            </div>
        </Specimen>
    );
}

export const EFFECT_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'effects-beam',
        section: 'effects',
        title: 'Beam',
        description: 'A light round the edge of a block at work.',
        source: 'ui/beam.tsx',
        tags: ['beam', 'loading', 'motion'],
        render: () => <BeamDemo />,
    },
    {
        id: 'effects-orb',
        section: 'effects',
        title: 'Orb',
        description: 'A dotted orb beside a status that lasts.',
        source: 'ui/orb.tsx',
        tags: ['orb', 'status', 'motion'],
        render: () => <OrbDemo />,
    },
    {
        id: 'effects-wait',
        section: 'effects',
        title: 'Loading',
        description: 'The working orb where something is on its way.',
        source: 'ui/wait.tsx',
        tags: ['loading', 'orb', 'wait', 'busy'],
        render: () => <WaitDemo />,
    },
];
