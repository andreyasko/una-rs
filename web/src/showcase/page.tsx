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
import { swap } from '../app/transition';
import { density, setDensity } from '../app/theme';
import { AVATAR_SPECIMENS } from './sections/avatars';
import { BUTTON_SPECIMENS } from './sections/buttons';
import { CARD_SPECIMENS } from './sections/cards';
import { INPUT_SPECIMENS } from './sections/inputs';
import { OVERLAY_SPECIMENS } from './sections/overlays';
import { SIZING_SPECIMENS } from './sections/sizing';
import { TOKEN_SPECIMENS } from './sections/tokens';
import { WEBMCP_SPECIMENS } from './sections/webmcp';
import type { SectionId, SpecimenMeta } from './specimen';
import './showcase.css';

type TabDef = { id: SectionId; label: string; path: string };

const TABS: TabDef[] = [
    { id: 'all', label: 'All', path: '/ui' },
    { id: 'sizing', label: 'Sizing & Scale', path: '/ui/sizing' },
    { id: 'webmcp', label: 'WebMCP & Compare', path: '/ui/webmcp' },
    { id: 'buttons', label: 'Buttons & Chips', path: '/ui/buttons' },
    { id: 'inputs', label: 'Inputs & Pickers', path: '/ui/inputs' },
    { id: 'avatars', label: 'Avatars & Bylines', path: '/ui/avatars' },
    { id: 'cards', label: 'Cards & Feeds', path: '/ui/cards' },
    { id: 'overlays', label: 'Overlays & Menus', path: '/ui/overlays' },
    { id: 'tokens', label: 'Tokens', path: '/ui/tokens' },
];

const ALL_SPECIMENS: SpecimenMeta[] = [
    ...SIZING_SPECIMENS,
    ...WEBMCP_SPECIMENS,
    ...BUTTON_SPECIMENS,
    ...INPUT_SPECIMENS,
    ...AVATAR_SPECIMENS,
    ...CARD_SPECIMENS,
    ...OVERLAY_SPECIMENS,
    ...TOKEN_SPECIMENS,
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

export function UiShowcase(): JSX.Element {
    const loc = useLocation();
    const [query, setQuery] = createSignal('');
    const [dir, setDir] = createSignal<'ltr' | 'rtl'>('ltr');
    const [width, setWidth] = createSignal<'full' | 'tablet' | 'phone'>('full');
    const [theme, setTheme] = createSignal<'auto' | 'light' | 'dark'>(
        (document.documentElement.dataset.theme as 'light' | 'dark' | undefined) ?? 'auto',
    );

    const prevTheme = document.documentElement.dataset.theme;
    onCleanup(() => {
        if (prevTheme) document.documentElement.dataset.theme = prevTheme;
        else delete document.documentElement.dataset.theme;
    });

    const applyTheme = (next: 'auto' | 'light' | 'dark') => {
        setTheme(next);
        if (next === 'auto') delete document.documentElement.dataset.theme;
        else document.documentElement.dataset.theme = next;
    };

    const activeSection = createMemo<SectionId>(() => sectionFromPath(loc.pathname));

    const matchedAll = createMemo(() => ALL_SPECIMENS.filter((s) => matchesQuery(s, query())));

    const countFor = (id: SectionId) =>
        id === 'all' ? matchedAll().length : matchedAll().filter((s) => s.section === id).length;

    const visible = createMemo(() => {
        const sec = activeSection();
        return sec === 'all' ? matchedAll() : matchedAll().filter((s) => s.section === sec);
    });

    const switchTab = (tab: TabDef) => {
        if (tab.id === activeSection()) return;
        const fromIdx = TABS.findIndex((t) => t.id === activeSection());
        const toIdx = TABS.findIndex((t) => t.id === tab.id);
        swap(() => navigate(tab.path, { replace: false, scroll: false }), 'section', undefined, toIdx >= fromIdx ? 'forward' : 'back');
    };

    return (
        <div class="page ui-lab">
            <header class="ui-lab-head">
                <div class="ui-lab-title-row">
                    <h1>UI Components &amp; WebMCP Lab</h1>
                    <span class="chip accent">Non-production preview · /ui</span>
                </div>
                <p class="ui-lab-lead">
                    Live preview of <code>web/</code> primitives, real block &amp; member cards, existing <code>@ui-sdk/solid</code> wrappers,
                    and new UI SDK candidates weighed side-by-side with plain semantic HTML and WebMCP agent tooling.
                </p>
            </header>

            <div class="ui-lab-bar">
                <div class="ui-lab-controls">
                    <div class="ui-lab-search">
                        <input
                            class="ui-input small"
                            type="search"
                            aria-label="Search components"
                            placeholder="Search components, classes, or @ui-sdk primitives (e.g. otp, chip, dialog, webmcp)…"
                            value={query()}
                            onInput={(e) => setQuery(e.currentTarget.value)}
                        />
                        <Show when={query()}>
                            <button type="button" class="button ghost small" onClick={() => setQuery('')}>
                                Clear
                            </button>
                        </Show>
                    </div>

                    <div class="ui-lab-toggles" aria-label="Preview controls">
                        <button
                            type="button"
                            class="button chip"
                            aria-pressed={density() === 'compact' ? 'true' : 'false'}
                            onClick={() => setDensity(density() === 'compact' ? 'standard' : 'compact')}
                        >
                            Density: {density()}
                        </button>
                        <button
                            type="button"
                            class="button chip"
                            aria-pressed={theme() === 'light' ? 'true' : 'false'}
                            onClick={() => applyTheme(theme() === 'light' ? 'dark' : 'light')}
                        >
                            Theme: {theme()}
                        </button>
                        <button
                            type="button"
                            class="button chip"
                            aria-pressed={dir() === 'rtl' ? 'true' : 'false'}
                            onClick={() => setDir((d) => (d === 'ltr' ? 'rtl' : 'ltr'))}
                        >
                            Dir: {dir().toUpperCase()}
                        </button>
                        <button
                            type="button"
                            class="button chip"
                            aria-pressed={width() === 'phone' ? 'true' : 'false'}
                            onClick={() => setWidth((w) => (w === 'full' ? 'tablet' : w === 'tablet' ? 'phone' : 'full'))}
                        >
                            Width: {width()}
                        </button>
                    </div>
                </div>

                <nav class="ui-lab-tabs" aria-label="Component sections">
                    <For each={TABS}>
                        {(tab) => {
                            const n = () => countFor(tab.id);
                            return (
                                <button
                                    type="button"
                                    class="button chip"
                                    aria-current={activeSection() === tab.id ? 'page' : undefined}
                                    onClick={() => switchTab(tab)}
                                >
                                    <span>{tab.label}</span>
                                    <span class="ui-lab-count">{n()}</span>
                                </button>
                            );
                        }}
                    </For>
                </nav>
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
                        {(item) => <section class="ui-lab-section">{item.render()}</section>}
                    </For>
                </Show>
            </div>
        </div>
    );
}
