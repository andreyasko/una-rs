import { createSignal } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { ActionBtn, ToggleBtn } from '../../ui/field-input';
import { supportsLiquidGlass } from '../../ui/floating';
import { Pagination } from '../../ui/pagination';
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
            title="Button variants"
            description="Every button in web/ uses one set of classes from src/ui/controls.css (enforced by npm run check-build)."
            source="controls.css"
            tags={['button', 'primary', 'ghost', 'bordered', 'danger', 'link']}
            foot={<code>.button · .button.primary · .button.ghost · .button.bordered · .button.danger · .button.link</code>}
        >
            <div class="ui-specimen-row">
                <button type="button" class="button">Secondary</button>
                <button type="button" class="button primary">Primary</button>
                <button type="button" class="button ghost">Ghost</button>
                <button type="button" class="button bordered">Bordered</button>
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
                <span class="button-group pill bordered" role="group" aria-label="Votes">
                    <button type="button" class="button ghost icon mini" aria-label="Vote up">
                        <PlusIcon />
                    </button>
                    <button type="button" class="button ghost icon mini" aria-label="Vote down">
                        <XIcon />
                    </button>
                </span>
                <button type="button" class="button bordered mini pill">
                    <SearchIcon />
                    12
                </button>
                <span data-changed="">
                    <button type="button" class="button icon small list-views-menu" aria-label="Display, 2 options changed">
                        <SearchIcon />
                        <span class="u-corner-count" aria-hidden="true">2</span>
                    </button>
                </span>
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
            title="Sizes and icon buttons (5-step UNA / NEO scale)"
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
            title="Chips, ARIA toggle states and the @ui-sdk/solid toggle"
            description="States come from ARIA attributes (aria-pressed, aria-selected, aria-current). Right side shows @ui-sdk/solid Toggle & Button with source tracking."
            source="controls.css + @ui-sdk/solid"
            tags={['chip', 'aria-pressed', 'toggle']}
        >
            <div class="ui-compare">
                <div class="ui-compare-col">
                    <div class="ui-compare-col-head">
                        <h3>Native chips and ARIA toggles</h3>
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
                            Subscribe
                        </button>
                        <button type="button" class="button chip" aria-pressed={filter() === 'posts' ? 'true' : 'false'} onClick={() => setFilter('posts')}>
                            Posts
                        </button>
                        <button type="button" class="button chip" aria-pressed={filter() === 'groups' ? 'true' : 'false'} onClick={() => setFilter('groups')}>
                            Groups
                        </button>
                        <button type="button" class="button chip" aria-pressed={filter() === 'people' ? 'true' : 'false'} onClick={() => setFilter('people')}>
                            People
                        </button>
                    </div>
                </div>

                <div class="ui-compare-col">
                    <div class="ui-compare-col-head">
                        <h3>@ui-sdk/solid toggle and button</h3>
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

function ButtonGroupsAndPaginationDemo(): JSX.Element {
    const [page, setPage] = createSignal(1);
    const total = 24;
    const perPage = 6;
    const from = () => (page() - 1) * perPage + 1;
    const to = () => Math.min(page() * perPage, total);

    return (
        <Specimen
            id="buttons-groups-pagination"
            title="Button groups & small chevron pagination"
            description="Unified resting fill, short centered 1px hairline divider (16px small / 20px regular / 12px mini), transparent disabled segments (0.4 opacity, no split box), and 36x36 small chevron pagination."
            source="controls.css + ui/pagination.tsx"
            tags={['button-group', 'pagination', 'divider', 'disabled']}
            foot={<code>.button-group · .ui-pagination · 36×36px small · 16px chevron</code>}
        >
            <div class="ui-specimen-row">
                <div class="button-group" role="group" aria-label="Regular group">
                    <button type="button" class="button">Edit</button>
                    <button type="button" class="button">Share</button>
                    <button type="button" class="button" disabled>Disabled</button>
                </div>
                <div class="button-group small" role="group" aria-label="Small primary group">
                    <button type="button" class="button primary small">Publish</button>
                    <button type="button" class="button primary small">Schedule</button>
                </div>
                <div class="button-group small accent" role="group" aria-label="Active filter group">
                    <button type="button" class="button chip small" aria-pressed="true">Discussions</button>
                    <button type="button" class="button icon small" aria-label="Clear Discussions filter"><XIcon /></button>
                </div>
            </div>
            <div class="ui-specimen-row">
                <Pagination
                    label="Sample pagination"
                    previousLabel="Previous"
                    nextLabel="Next"
                    hasPrevious={page() > 1}
                    hasNext={to() < total}
                    range={`${from()}–${to()} of ${total}`}
                    onPrevious={() => setPage((p) => Math.max(1, p - 1))}
                    onNext={() => setPage((p) => (p * perPage < total ? p + 1 : p))}
                />
            </div>
        </Specimen>
    );
}

function FloatingSurfaceDemo(): JSX.Element {
    const [activeFilter, setActiveFilter] = createSignal<'feed' | 'media' | 'chat'>('feed');
    const [contrastPreview, setContrastPreview] = createSignal<'default' | 'more'>('default');
    const webglCapable = supportsLiquidGlass();

    return (
        <Specimen
            id="buttons-floating"
            title="Floating surface (default vs. floating)"
            description="Intent stays in variant (secondary, primary, ghost, danger). Material/elevation moves to an orthogonal surface axis: default for in-flow cards and forms, floating strictly for overlay chrome (bars, FABs, media overlays)."
            source="controls.css + ui/floating.ts"
            tags={['floating', 'glass', 'floating-bar', 'surface']}
            foot={
                <>
                    <code>.button.floating · .button-group.floating · .floating-bar</code>
                    <span>{webglCapable ? 'WebGL liquid-glass upgrade eligible' : 'CSS baseline active (reduced motion/contrast or no WebGL)'}</span>
                </>
            }
        >
            <div class="ui-specimen-row">
                <span class="chip">Preview surface contrast:</span>
                <button
                    type="button"
                    class="button chip"
                    aria-pressed={contrastPreview() === 'default' ? 'true' : 'false'}
                    onClick={() => setContrastPreview('default')}
                >
                    Glass baseline
                </button>
                <button
                    type="button"
                    class="button chip"
                    aria-pressed={contrastPreview() === 'more' ? 'true' : 'false'}
                    onClick={() => setContrastPreview('more')}
                >
                    More contrast / reduced transparency
                </button>
            </div>

            <div class="ui-floating-stage" data-contrast={contrastPreview() === 'more' ? 'more' : undefined}>
                <div class="ui-floating-overlay">
                    <div class="floating-bar" role="toolbar" aria-label="Floating overlay navigation">
                        <button
                            type="button"
                            class="button ghost small"
                            aria-pressed={activeFilter() === 'feed' ? 'true' : 'false'}
                            onClick={() => setActiveFilter('feed')}
                        >
                            Feed
                        </button>
                        <button
                            type="button"
                            class="button ghost small"
                            aria-pressed={activeFilter() === 'media' ? 'true' : 'false'}
                            onClick={() => setActiveFilter('media')}
                        >
                            Media
                        </button>
                        <button
                            type="button"
                            class="button ghost small"
                            aria-pressed={activeFilter() === 'chat' ? 'true' : 'false'}
                            onClick={() => setActiveFilter('chat')}
                        >
                            Chat
                        </button>
                        <button type="button" class="button primary small">
                            <PlusIcon />
                            New
                        </button>
                    </div>

                    <div class="ui-specimen-row">
                        <button type="button" class="button floating icon" aria-label="Search overlay">
                            <SearchIcon />
                        </button>
                        <button type="button" class="button primary floating icon" aria-label="Create floating action">
                            <PlusIcon />
                        </button>
                    </div>
                </div>

                <div class="ui-floating-backdrop-pattern" aria-hidden="true">
                    <div class="ui-floating-tile"><strong>Web</strong> — CSS backdrop-filter baseline + lazy WebGL liquid-glass hook</div>
                    <div class="ui-floating-tile"><strong>iOS</strong> — Native Liquid Glass (iOS 26+) / .ultraThinMaterial fallback</div>
                    <div class="ui-floating-tile"><strong>Android</strong> — Material 3 elevated floating pills &amp; FABs</div>
                </div>

                <div class="ui-floating-overlay">
                    <div class="button-group floating" role="group" aria-label="Floating joined actions">
                        <button type="button" class="button small">
                            <HeartIcon />
                            Like
                        </button>
                        <button type="button" class="button small">Share</button>
                        <button type="button" class="button small" disabled>Mute</button>
                    </div>

                    <div class="ui-specimen-row">
                        <button type="button" class="button floating small">
                            Floating secondary
                        </button>
                        <button type="button" class="button primary floating small">
                            Floating primary
                        </button>
                        <button type="button" class="button danger floating small">
                            Remove
                        </button>
                    </div>
                </div>
            </div>
        </Specimen>
    );
}

function ButtonsVsLinksDemo(): JSX.Element {
    return (
        <Specimen
            id="buttons-links"
            title="Buttons vs. links vs. button-links"
            description="No duplicate ButtonLink variant tree: navigation stays an <a> element so middle-click, copy-URL, view transitions, and screen readers work natively, while controls.css styles <a class='button'> pixel-identically to <button class='button'>."
            source="controls.css + ui/floating.ts"
            tags={['a', 'button', 'link', 'button-link']}
            foot={<code>&lt;a href&gt; · &lt;button class="button link"&gt; · &lt;a class="button [variant]"&gt; · &lt;button class="button [variant]"&gt;</code>}
        >
            <div class="ui-compare">
                <div class="ui-compare-col">
                    <div class="ui-compare-col-head">
                        <h3>Real navigation links (&lt;a&gt;)</h3>
                        <span class="chip">DOM: &lt;a href&gt;</span>
                    </div>
                    <div class="ui-specimen-row">
                        <a href="#buttons-variants">Plain inline link</a>
                        <a href="#buttons-variants" class="button small">
                            Secondary link CTA
                        </a>
                        <a href="#buttons-floating" class="button primary small">
                            Primary link CTA
                        </a>
                        <a href="#buttons-sizes" class="button ghost small icon" aria-label="Inspect sizes section">
                            <SearchIcon />
                        </a>
                    </div>
                    <p class="ui-compare-note">Right-click, Cmd/Ctrl+click, and View Transitions all work natively.</p>
                </div>

                <div class="ui-compare-col">
                    <div class="ui-compare-col-head">
                        <h3>In-page actions (&lt;button&gt;)</h3>
                        <span class="chip accent">DOM: &lt;button&gt;</span>
                    </div>
                    <div class="ui-specimen-row">
                        <button type="button" class="button link">Inline text action</button>
                        <button type="button" class="button small">
                            Secondary action
                        </button>
                        <button type="button" class="button primary small">
                            Primary action
                        </button>
                        <button type="button" class="button ghost small icon" aria-label="Favorite action">
                            <HeartIcon />
                        </button>
                    </div>
                    <p class="ui-compare-note">Use .button.link strictly for actions inside text (Reply, Show more, Cancel) — never for navigation.</p>
                </div>
            </div>
        </Specimen>
    );
}

export const BUTTON_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'buttons-variants',
        section: 'buttons',
        title: 'Button variants',
        description: 'Secondary, primary, ghost, danger, inline link, icons, disabled and aria-disabled states.',
        source: 'controls.css',
        tags: ['button', 'primary', 'ghost', 'danger', 'link', 'disabled'],
        render: () => <VariantsDemo />,
    },
    {
        id: 'buttons-floating',
        section: 'buttons',
        title: 'Floating surface (glass / native overlay chrome)',
        description: 'Orthogonal surface axis (default vs floating): CSS glass baseline on web with lazy WebGL Liquid Glass hook, native Liquid Glass on iOS 26+, Material 3 elevated pills on Android.',
        source: 'controls.css + ui/floating.ts',
        tags: ['floating', 'glass', 'surface', 'overlay', 'floating-bar'],
        render: () => <FloatingSurfaceDemo />,
    },
    {
        id: 'buttons-links',
        section: 'buttons',
        title: 'Buttons vs. links vs. button-links',
        description: 'Keep navigation as real <a> elements styled with .button classes instead of duplicating a separate ButtonLink variant matrix.',
        source: 'controls.css + ui/floating.ts',
        tags: ['link', 'anchor', 'button-link', 'semantics', 'a11y'],
        render: () => <ButtonsVsLinksDemo />,
    },
    {
        id: 'buttons-groups-pagination',
        section: 'buttons',
        title: 'Button groups and small pagination',
        description: 'Joined button groups with continuous resting surface, centered hairline dividers, muted disabled segments, and 36x36 small chevron pagination.',
        source: 'controls.css + ui/pagination.tsx',
        tags: ['button-group', 'pagination', 'divider', 'disabled'],
        render: () => <ButtonGroupsAndPaginationDemo />,
    },
    {
        id: 'buttons-sizes',
        section: 'buttons',
        title: 'Sizes and icon buttons',
        description: '5-step UNA/NEO scale (28/36/44/52/60px standard; 24/32/40/48/56px compact) and accessible square icon buttons.',
        source: 'controls.css',
        tags: ['small', 'large', 'icon', 'size'],
        render: () => <SizesAndIconsDemo />,
    },
    {
        id: 'buttons-chips',
        section: 'buttons',
        title: 'Chips, ARIA toggles and the @ui-sdk/solid toggle',
        description: 'Static pills, removable chips, filter toggles, and UI SDK Toggle/Button comparison.',
        source: 'controls.css + @ui-sdk/solid',
        tags: ['chip', 'pill', 'toggle', 'aria-pressed', 'filter'],
        render: () => <ChipsAndStatesDemo />,
    },
];
