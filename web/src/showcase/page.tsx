/**
 * Non-production component showcase and UI SDK / WebMCP evaluation lab (`/ui`,
 * `/ui/<section>`).
 *
 * Loaded lazily from `main.tsx` so zero bytes of showcase code or `@ui-sdk/*`
 * enter the 50 KB first-load budget. Gated to 404 in production by `una-web`.
 */
import { createMemo, createSignal, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { navigate, useLocation } from '../app/router';
import { density, setDensity, withoutTransitions } from '../app/theme';
import { IconToggle, IconToggleGroup, ToolBar, ToolBarSep, type IconToggleOption } from '../ui/toolbar';
import { AVATAR_SPECIMENS } from './sections/avatars';
import { BUTTON_SPECIMENS } from './sections/buttons';
import { CARD_SPECIMENS } from './sections/cards';
import { FRAME_SPECIMENS } from './sections/frame';
import { INPUT_SPECIMENS } from './sections/inputs';
import { OVERLAY_SPECIMENS } from './sections/overlays';
import { REFERENCE_SPECIMENS } from './sections/reference';
import { SIZING_SPECIMENS } from './sections/sizing';
import { TAB_SPECIMENS } from './sections/tabs';
import { TOKEN_SPECIMENS } from './sections/tokens';
import { VIEW_SPECIMENS } from './sections/views';
import { WEBMCP_SPECIMENS } from './sections/webmcp';
import type { SectionId, SpecimenMeta } from './specimen';
import './showcase.css';

type TabDef = { id: SectionId; label: string; path: string };

/** The router keeps the scroll position for these links (`noscroll`). */
const KEEP_SCROLL = { noscroll: '' } as Record<string, string>;
type WidthMode = 'full' | 'tablet' | 'phone';

const TABS: TabDef[] = [
    { id: 'all', label: 'All', path: '/ui' },
    { id: 'reference', label: 'Reference', path: '/ui/reference' },
    { id: 'sizing', label: 'Sizing', path: '/ui/sizing' },
    { id: 'webmcp', label: 'WebMCP', path: '/ui/webmcp' },
    { id: 'buttons', label: 'Buttons', path: '/ui/buttons' },
    { id: 'inputs', label: 'Inputs', path: '/ui/inputs' },
    { id: 'tabs', label: 'Tabs', path: '/ui/tabs' },
    { id: 'avatars', label: 'Avatars', path: '/ui/avatars' },
    { id: 'cards', label: 'Cards', path: '/ui/cards' },
    { id: 'overlays', label: 'Overlays', path: '/ui/overlays' },
    { id: 'frame', label: 'Frame', path: '/ui/frame' },
    { id: 'tokens', label: 'Tokens', path: '/ui/tokens' },
    { id: 'views', label: 'Views', path: '/ui/views' },
];

const ALL_SPECIMENS: SpecimenMeta[] = [
    // Each section opens with its segment's table across UNA, NEO and una-rs.
    ...REFERENCE_SPECIMENS,
    ...SIZING_SPECIMENS,
    ...WEBMCP_SPECIMENS,
    ...BUTTON_SPECIMENS,
    ...INPUT_SPECIMENS,
    ...TAB_SPECIMENS,
    ...AVATAR_SPECIMENS,
    ...CARD_SPECIMENS,
    ...OVERLAY_SPECIMENS,
    ...FRAME_SPECIMENS,
    ...TOKEN_SPECIMENS,
    ...VIEW_SPECIMENS,
];

const CompactIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M4 6h16M4 10h16M4 14h16M4 18h16" />
    </svg>
);

const RulerIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 15 15 3l6 6L9 21zM7 11l2 2M10 8l2 2M13 5l2 2" />
    </svg>
);

const MoonIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z" />
    </svg>
);

const RtlIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M10 4v12M14 4v12M10 4H7.5a3.5 3.5 0 0 0 0 7H10M20 18H4m0 0 3-3m-3 3 3 3" />
    </svg>
);

const DesktopIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="2" y="3" width="20" height="14" rx="2" />
        <path d="M8 21h8M12 17v4" />
    </svg>
);

const TabletIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="4" y="2" width="16" height="20" rx="2" />
        <path d="M12 18h.01" />
    </svg>
);

const PhoneIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="5" y="2" width="14" height="20" rx="2" />
        <path d="M12 18h.01" />
    </svg>
);

const ClearIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
    </svg>
);

const WIDTH_OPTIONS: IconToggleOption<WidthMode>[] = [
    { value: 'full', label: 'Full width', icon: DesktopIcon },
    { value: 'tablet', label: 'Tablet width (768 px)', icon: TabletIcon },
    { value: 'phone', label: 'Phone width (375 px)', icon: PhoneIcon },
];

function sectionFromPath(pathname: string): SectionId {
    const clean = pathname.replace(/\/+$/, '');
    const match = TABS.find((t) => t.path === clean);
    return match ? match.id : 'all';
}

function matchesQuery(item: SpecimenMeta, query: string): boolean {
    const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length === 0) return true;
    const hay = `${item.title} ${item.description} ${item.source} ${item.section} ${item.tags.join(' ')}`.toLowerCase();
    return words.every((w) => hay.includes(w));
}

function isCurrentlyDark(): boolean {
    const t = document.documentElement.dataset.theme;
    if (t === 'dark') return true;
    if (t === 'light') return false;
    return typeof window !== 'undefined' && window.matchMedia('(prefers-color-scheme: dark)').matches;
}

export function UiShowcase(): JSX.Element {
    const loc = useLocation();
    const [query, setQuery] = createSignal('');
    const [dir, setDir] = createSignal<'ltr' | 'rtl'>('ltr');
    const [width, setWidth] = createSignal<WidthMode>('full');
    // The owner's proposed button sizing (sections/spec-check.tsx), on every specimen but the check that compares it.
    const [proposed, setProposed] = createSignal(new URLSearchParams(location.search).get('sizing') === 'proposed');
    const [dark, setDark] = createSignal<boolean>(isCurrentlyDark());

    const prevTheme = document.documentElement.dataset.theme;
    onCleanup(() => {
        if (prevTheme) document.documentElement.dataset.theme = prevTheme;
        else delete document.documentElement.dataset.theme;
    });

    const toggleDark = (next: boolean) => {
        setDark(next);
        withoutTransitions(() => (document.documentElement.dataset.theme = next ? 'dark' : 'light'));
    };

    const activeSection = createMemo<SectionId>(() => sectionFromPath(loc.pathname));

    const matchedAll = createMemo(() => ALL_SPECIMENS.filter((s) => matchesQuery(s, query())));

    const countOf = (id: SectionId) => (id === 'all' ? matchedAll().length : matchedAll().filter((s) => s.section === id).length);

    const visible = createMemo(() => {
        const sec = activeSection();
        return sec === 'all' ? matchedAll() : matchedAll().filter((s) => s.section === sec);
    });

    return (
        <div class="page ui-lab">
            <header class="ui-lab-head">
                <h1>UI Lab</h1>
            </header>

            <div class="ui-lab-bar">
                <div class="ui-lab-controls">
                    <div class="ui-lab-search">
                        <input
                            class="ui-input small"
                            type="search"
                            aria-label="Search components"
                            placeholder="Search components, tokens, or @ui-sdk primitives…"
                            value={query()}
                            onInput={(e) => setQuery(e.currentTarget.value)}
                        />
                        <Show when={query()}>
                            <button type="button" class="button ghost icon small" aria-label="Clear search" onClick={() => setQuery('')}>
                                <ClearIcon />
                            </button>
                        </Show>
                    </div>

                    <ToolBar label="Preview options">
                        <IconToggle
                            label="Compact density"
                            pressed={density() === 'compact'}
                            onPressedChange={(p) => setDensity(p ? 'compact' : 'standard')}
                        >
                            <CompactIcon />
                        </IconToggle>
                        <IconToggle label="Proposed sizing" pressed={proposed()} onPressedChange={setProposed}>
                            <RulerIcon />
                        </IconToggle>
                        <IconToggle label="Dark theme" pressed={dark()} onPressedChange={toggleDark}>
                            <MoonIcon />
                        </IconToggle>
                        <IconToggle
                            label="Right-to-left"
                            pressed={dir() === 'rtl'}
                            onPressedChange={(p) => setDir(p ? 'rtl' : 'ltr')}
                        >
                            <RtlIcon />
                        </IconToggle>
                        <ToolBarSep />
                        <IconToggleGroup<WidthMode>
                            label="Preview width"
                            value={width()}
                            options={WIDTH_OPTIONS}
                            onValueChange={(w) => setWidth(w)}
                        />
                    </ToolBar>
                </div>

                <nav class="u-tabs ui-lab-sections" data-variant="capsule" aria-label="Component sections" data-ui="ui-sections" data-vt-nav data-vt-indicator="chip">
                    <For each={TABS}>
                        {(tab) => (
                            <a class="u-tab" href={tab.path} {...KEEP_SCROLL} data-section={tab.id} aria-current={activeSection() === tab.id ? 'page' : undefined}>
                                <span>{tab.label}</span>
                                <span class="u-tab-count">
                                    <span class="visually-hidden"> (</span>
                                    {countOf(tab.id)}
                                    <span class="visually-hidden">)</span>
                                </span>
                            </a>
                        )}
                    </For>
                </nav>
                <p class="visually-hidden" role="status">
                    {query().trim() ? (visible().length === 1 ? '1 component' : `${visible().length} components`) : ''}
                </p>
            </div>

            <div class="ui-lab-stage" dir={dir()} data-width={width()}>
                <Show
                    when={visible().length > 0}
                    fallback={
                        <div class="ui-empty-box">
                            <strong>No components match &ldquo;{query()}&rdquo;</strong>
                            <p class="ui-specimen-desc">
                                Try searching in All sections or clearing your search query.
                            </p>
                            <button type="button" class="button small" onClick={() => { setQuery(''); navigate('/ui'); }}>
                                Show all components
                            </button>
                        </div>
                    }
                >
                    <For each={visible()}>
                        {(item) => (
                            <section class="ui-lab-section" data-sizing={proposed() && item.id !== 'sizing-spec-check' ? 'proposed' : undefined}>
                                {item.render()}
                            </section>
                        )}
                    </For>
                </Show>
            </div>
        </div>
    );
}
