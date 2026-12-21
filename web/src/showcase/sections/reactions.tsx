/**
 * React and votes as an item's bar draws them (`social/react-button.tsx`, `ScoreView` in `social/actions.tsx`),
 * standard and compact, at an item's size and a comment's. The state is this page's own: nothing is written.
 */
import { createSignal, For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { ScoreView } from '../../social/actions';
import { ReactButton } from '../../social/react-button';
import { Specimen, type SpecimenMeta } from '../specimen';

const KINDS = ['like', 'love', 'laugh', 'wow', 'sad', 'angry'];

function Bar(props: { size: 'small' | 'mini' }): JSX.Element {
    const [given, setGiven] = createSignal<string | null>(null);
    const [vote, setVote] = createSignal<1 | -1 | null>(null);
    return (
        <div class="social-bar" data-ui="reactions-bar" data-size={props.size}>
            <ReactButton size={props.size} kinds={KINDS} given={given()} count={3 + (given() ? 1 : 0)} onReact={setGiven} onList={() => {}} />
            <ScoreView bordered size={props.size === 'mini' ? 'compact' : 'regular'} score={12 + (vote() ?? 0)} vote={vote()} onVote={(v) => setVote(vote() === v ? null : v)} />
        </div>
    );
}

function ReactionsSpecimen(): JSX.Element {
    return (
        <Specimen
            id="overlays-reactions"
            title="React: a press gives the first, resting on it offers the others"
            description="The item bar's own button. Rest a mouse on it, hold a finger on it, or press ArrowDown; the bar under it never moves. Small on an item, mini on a comment."
            source="social/react-button.tsx + ui/reaction-picker.tsx"
            tags={['reactions', 'popover', 'hover', 'density']}
        >
            <div class="ui-account-grid">
                <For each={['standard', 'compact'] as const}>
                    {(density) => (
                        <div class="ui-density-box" data-density={density} data-ui="reactions-specimen">
                            <span class={density === 'compact' ? 'chip accent' : 'chip'}>{density === 'compact' ? 'Compact · pointer: fine' : 'Standard · touch-safe'}</span>
                            <Bar size="small" />
                            <Bar size="mini" />
                        </div>
                    )}
                </For>
            </div>
        </Specimen>
    );
}

export const REACTIONS_SPECIMEN: SpecimenMeta = {
    id: 'overlays-reactions',
    section: 'overlays',
    title: 'React: a press gives the first, resting on it offers the others',
    description: 'The item bar’s reaction button and the choice over the page, standard and compact.',
    source: 'social/react-button.tsx + ui/reaction-picker.tsx',
    tags: ['reactions', 'popover', 'hover', 'density'],
    render: () => <ReactionsSpecimen />,
};
