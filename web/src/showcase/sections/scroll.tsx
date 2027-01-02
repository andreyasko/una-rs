/**
 * Scrollbars inside the page: a rounded box's own (`ui/scrollbar.tsx`), in a menu and a popover with more than they
 * can show and a card laid out as Studio's settings navigation, and the browser's thin one in the tokens' greys, which
 * every other box that scrolls has (app.css).
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Menu } from '../../ui/menu';
import { Popover } from '../../ui/popover';
import { ScrollBar } from '../../ui/scrollbar';
import { Specimen, type SpecimenMeta } from '../specimen';

const PLACES = ['Amsterdam', 'Berlin', 'Cairo', 'Dublin', 'Edinburgh', 'Florence', 'Geneva', 'Helsinki', 'Istanbul', 'Jakarta', 'Kyoto', 'Lisbon', 'Madrid', 'Nairobi', 'Oslo', 'Prague'];
const TITLE = 'Scrollbars: thin, round the corners';
const TAGS = ['scrollbar', 'scroll', 'menu', 'popover', 'studio', 'rtl'];

function Lines(): JSX.Element {
    return <For each={[...PLACES, ...PLACES]}>{(place) => <p class="ui-compare-note">{place}: a line of what the box holds.</p>}</For>;
}

function ScrollSpecimen(): JSX.Element {
    return (
        <Specimen
            id="overlays-scroll"
            title={TITLE}
            description="Every popup, dialog, sheet and list of the palette draws its own bar: 4 px, over its edge and round its corners, so rows keep their width. It shows while the pointer or the focus is in the box, or the box scrolls, and a mouse can drag it. A box with square corners has the browser’s thin bar."
            source="ui/scrollbar.tsx"
            tags={TAGS}
        >
            <div class="ui-specimen-row" data-ui="scroll-specimen">
                <Menu trigger="Menu that scrolls" triggerClass="button" pendingLabel="Working…" native={false} align="start" entries={PLACES.map((label) => ({ kind: 'action', value: label, label }))} />
                <Menu trigger="Menu that fits" triggerClass="button" pendingLabel="Working…" native={false} align="start" entries={PLACES.slice(0, 3).map((label) => ({ kind: 'action', value: label, label }))} />
                <Popover trigger="Popover that scrolls" triggerClass="button" title="Places" ui="scroll" align="start">
                    <Lines />
                </Popover>
            </div>
            <div class="ui-scroll-boxes">
                <div class="card ui-scroll-box" tabindex="0" role="region" aria-label="A card that scrolls" data-ui="scroll-card">
                    <Lines />
                    <ScrollBar />
                </div>
                <div class="ui-scroll-box square" tabindex="0" role="region" aria-label="A square box that scrolls" data-ui="scroll-square">
                    <Lines />
                </div>
            </div>
        </Specimen>
    );
}

export const SCROLL_SPECIMEN: SpecimenMeta = {
    id: 'overlays-scroll',
    section: 'overlays',
    title: TITLE,
    description: 'The bar of popups and rounded cards that scroll, and the thin one of everything else.',
    source: 'ui/scrollbar.tsx',
    tags: TAGS,
    render: () => <ScrollSpecimen />,
};
