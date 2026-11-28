import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { ActionBtn, ToggleBtn } from '../../ui/field-input';
import { Specimen, type SpecimenMeta } from '../specimen';

const PlusIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
    </svg>
);

const HeartIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z" />
    </svg>
);

const SearchIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="m21 21-4.3-4.3M4 11a7 7 0 1 0 14 0 7 7 0 1 0-14 0" />
    </svg>
);

const XIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
    </svg>
);

function VariantsDemo(): JSX.Element {
    return (
        <Specimen
            id="buttons-variants"
            title="Button Variants"
            description="Every button in web/ uses one set of classes from src/ui/controls.css (enforced by npm run check-build)."
            source="controls.css"
            tags={['button', 'primary', 'ghost', 'danger', 'link']}
            foot={<code>.button · .button.primary · .button.ghost · .button.danger · .button.link</code>}
        >
            <div class="ui-specimen-row">
                <button type="button" class="button">Secondary</button>
                <button type="button" class="button primary">Primary</button>
                <button type="button" class="button ghost">Ghost</button>
                <button type="button" class="button danger">Danger</button>
                <button type="button" class="button link">Inline link</button>
            </div>
            <div class="ui-specimen-row">
                <button type="button" class="button primary">
                    <PlusIcon />
                    New post
                </button>
                <button type="button" class="button">
                    <HeartIcon />
                    Like
                </button>
                <button type="button" class="button ghost">
                    <SearchIcon />
                    Search
                </button>
                <button type="button" class="button" disabled>Disabled</button>
                <button type="button" class="button primary" aria-disabled="true">Busy (aria-disabled)</button>
            </div>
        </Specimen>
    );
}

function SizesAndIconsDemo(): JSX.Element {
    return (
        <Specimen
            id="buttons-sizes"
            title="Sizes & Icon Buttons (5-Step UNA / NEO Scale)"
            description="Standard: 28px mini, 36px small, 44px regular, 52px large, 60px xlarge (with 44px touch hit expansion on mini & small). Compact (pointer: fine): 24 / 32 / 40 / 48 / 56px."
            source="controls.css"
            tags={['mini', 'small', 'large', 'xlarge', 'icon']}
            foot={<code>--control-xs (28/24) · -sm (36/32) · -md (44/40) · -lg (52/48) · -xl (60/56)</code>}
        >
            <div class="ui-specimen-row">
                <button type="button" class="button mini">Mini</button>
                <button type="button" class="button small">Small</button>
                <button type="button" class="button">Regular</button>
                <button type="button" class="button large">Large</button>
                <button type="button" class="button xlarge">XLarge</button>
            </div>
            <div class="ui-specimen-row">
                <button type="button" class="button icon mini" aria-label="Search mini"><SearchIcon /></button>
                <button type="button" class="button icon small" aria-label="Search small"><SearchIcon /></button>
                <button type="button" class="button icon" aria-label="Search regular"><SearchIcon /></button>
                <button type="button" class="button icon large" aria-label="Search large"><SearchIcon /></button>
                <button type="button" class="button icon xlarge" aria-label="Search xlarge"><SearchIcon /></button>
                <button type="button" class="button ghost icon" aria-label="Favorite"><HeartIcon /></button>
                <button type="button" class="button primary icon" aria-label="Create new"><PlusIcon /></button>
            </div>
        </Specimen>
    );
}

function ChipsAndStatesDemo(): JSX.Element {
    const [pressed, setPressed] = createSignal(true);
    const [filter, setFilter] = createSignal('posts');
    const [sdkStar, setSdkStar] = createSignal(false);
    const [sdkLog, setSdkLog] = createSignal('');

    return (
        <Specimen
            id="buttons-chips"
            title="Chips, ARIA Toggle States & @ui-sdk/solid Toggle"
            description="States come from ARIA attributes (aria-pressed, aria-selected, aria-current). Right side shows @ui-sdk/solid Toggle & Button with source tracking."
            source="controls.css + @ui-sdk/solid"
            tags={['chip', 'aria-pressed', 'toggle']}
        >
            <div class="ui-compare">
                <div class="ui-compare-col">
                    <div class="ui-compare-col-head">
                        <h4>Native Chips &amp; ARIA Toggles</h4>
                        <span class="chip">controls.css</span>
                    </div>
                    <div class="ui-specimen-row">
                        <span class="chip">Static pill</span>
                        <span class="chip accent">Accent pill</span>
                        <span class="chip">
                            Removable tag
                            <button type="button" class="chip-x" aria-label="Remove tag">
                                <XIcon />
                            </button>
                        </span>
                    </div>
                    <div class="ui-specimen-row">
                        <button
                            type="button"
                            class="button chip"
                            aria-pressed={pressed() ? 'true' : 'false'}
                            onClick={() => setPressed((p) => !p)}
                        >
                            {pressed() ? 'Subscribed' : 'Subscribe'}
                        </button>
                        <button type="button" class="button chip" aria-selected={filter() === 'posts' ? 'true' : 'false'} onClick={() => setFilter('posts')}>
                            Posts
                        </button>
                        <button type="button" class="button chip" aria-selected={filter() === 'groups' ? 'true' : 'false'} onClick={() => setFilter('groups')}>
                            Groups
                        </button>
                        <button type="button" class="button chip" aria-selected={filter() === 'people' ? 'true' : 'false'} onClick={() => setFilter('people')}>
                            People
                        </button>
                    </div>
                </div>

                <div class="ui-compare-col">
                    <div class="ui-compare-col-head">
                        <h4>@ui-sdk/solid Toggle &amp; Button</h4>
                        <span class="chip accent">agent-ready</span>
                    </div>
                    <div class="ui-specimen-row">
                        <ToggleBtn
                            label="Bookmark article"
                            variant="chip"
                            pressed={sdkStar()}
                            onPressedChange={(p, src) => {
                                setSdkStar(p);
                                setSdkLog(`Toggle → ${p} (${src})`);
                            }}
                        >
                            <HeartIcon />
                            {sdkStar() ? 'Bookmarked' : 'Bookmark'}
                        </ToggleBtn>
                        <ActionBtn
                            variant="danger"
                            size="small"
                            confirm="Delete draft post permanently"
                            onPress={(src) => setSdkLog(`ActionBtn pressed (${src})`)}
                        >
                            Delete draft
                        </ActionBtn>
                    </div>
                    <p class="ui-compare-note">{sdkLog() || 'Press either control or invoke via WebMCP / window.unaAgent.'}</p>
                </div>
            </div>
        </Specimen>
    );
}

export const BUTTON_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'buttons-variants',
        section: 'buttons',
        title: 'Button Variants',
        description: 'Secondary, primary, ghost, danger, inline link, icons, disabled and aria-disabled states.',
        source: 'controls.css',
        tags: ['button', 'primary', 'ghost', 'danger', 'link', 'disabled'],
        render: () => <VariantsDemo />,
    },
    {
        id: 'buttons-sizes',
        section: 'buttons',
        title: 'Sizes & Icon Buttons',
        description: '5-step UNA/NEO scale (28/36/44/52/60px standard; 24/32/40/48/56px compact) and accessible square icon buttons.',
        source: 'controls.css',
        tags: ['small', 'large', 'icon', 'size'],
        render: () => <SizesAndIconsDemo />,
    },
    {
        id: 'buttons-chips',
        section: 'buttons',
        title: 'Chips, ARIA Toggles & @ui-sdk/solid Toggle',
        description: 'Static pills, removable chips, filter toggles, and UI SDK Toggle/Button comparison.',
        source: 'controls.css + @ui-sdk/solid',
        tags: ['chip', 'pill', 'toggle', 'aria-pressed', 'filter'],
        render: () => <ChipsAndStatesDemo />,
    },
];
