/**
 * Who reacted to an item or a comment (docs/web-member-compose.md, "Who
 * reacted"): opened from the reaction count on its bar, a sheet (a dialog
 * in the middle on a wide screen) with a tab for all reactions and one for
 * each kind that has any, each a list of people newest first, a page at a
 * time (`GET /content/{id}/reactions`, the keyset cursor), with "Show more"
 * moving focus to the first it added. una-rs leaves out people the viewer
 * and they have blocked, either way. Loaded when first opened.
 *
 * The tabs are a tab list (arrows, Home and End move between them, as the
 * pattern has it), the selected one focused once the sheet is open; each
 * tab's people are read once, when it is first shown.
 * Following a person's link closes the sheet.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { profileHref } from '../blocks/parts';
import { PersonRow } from '../rows/person-row';
import { Sheet } from '../ui/dialog';
import { glyph, kindName } from './react-button';
import * as api from './api';
import { tabsOf, type Tab } from './state';

type Listed = { items: api.ReactedBy[]; next: string | null; loaded: boolean; loading: boolean; error: unknown };

const empty = (): Listed => ({ items: [], next: null, loaded: false, loading: false, error: null });

export function Reactors(props: { id: string; total: number; counts: Record<string, number> | null; kinds: string[]; opener: HTMLElement | null; onClosed: () => void }): JSX.Element {
    // Opened once it is in the page, as a sheet opened by a press is, so it takes focus as it opens.
    const [open, setOpen] = createSignal(false);
    requestAnimationFrame(() => setOpen(true));
    const [counts, setCounts] = createSignal(props.counts);
    const [total, setTotal] = createSignal(props.total);
    const [at, setAt] = createSignal<string | null>(null);
    const [lists, setLists] = createSignal<Record<string, Listed>>({});
    let panel: HTMLDivElement | undefined;
    let tablist: HTMLDivElement | undefined;
    const keyOf = (kind: string | null) => kind ?? '';
    const listOf = (kind: string | null) => lists()[keyOf(kind)] ?? empty();
    const put = (kind: string | null, change: (l: Listed) => Listed) => setLists((all) => ({ ...all, [keyOf(kind)]: change(all[keyOf(kind)] ?? empty()) }));

    // The bar knows the counts by kind once the server said them; else they are asked for once, for the tabs.
    if (!props.counts)
        void api.summary(props.id).then(
            (s) => {
                setCounts(s.stats.reaction_counts);
                setTotal(s.stats.reactions);
            },
            () => {},
        );
    const tabs = () => tabsOf(total(), counts(), props.kinds);

    const load = async (kind: string | null, pressed: boolean) => {
        const now = listOf(kind);
        if (now.loading || (now.loaded && now.next === null)) return;
        put(kind, (l) => ({ ...l, loading: true, error: null }));
        try {
            const page = await api.reactedBy(props.id, kind, now.loaded ? now.next : null);
            const first = page.items.find((r) => !now.items.some((x) => x.profile.id === r.profile.id));
            put(kind, (l) => ({ items: [...l.items, ...page.items.filter((r) => !l.items.some((x) => x.profile.id === r.profile.id))], next: page.next_cursor, loaded: true, loading: false, error: null }));
            if (pressed && first) queueMicrotask(() => requestAnimationFrame(() => panel?.querySelector<HTMLElement>(`[data-profile="${CSS.escape(first.profile.id)}"] a`)?.focus()));
        } catch (e) {
            put(kind, (l) => ({ ...l, loading: false, error: e }));
        }
    };
    queueMicrotask(() => void load(null, false));

    const choose = (kind: string | null, focus: boolean) => {
        setAt(kind);
        if (!listOf(kind).loaded) void load(kind, false);
        if (focus) queueMicrotask(() => tablist?.querySelector<HTMLElement>(`[role="tab"][aria-selected="true"]`)?.focus());
    };
    const onKey = (e: KeyboardEvent) => {
        const list = tabs();
        const i = list.findIndex((tab) => tab.kind === at());
        const rtl = getComputedStyle(e.currentTarget as Element).direction === 'rtl';
        const step = { ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1 }[e.key];
        let next: number | null = null;
        if (step !== undefined) next = (i + step + list.length) % list.length;
        else if (e.key === 'Home') next = 0;
        else if (e.key === 'End') next = list.length - 1;
        if (next === null) return;
        e.preventDefault();
        choose(list[next]!.kind, true);
    };
    const tabName = (tab: Tab) => (tab.kind === null ? t('web.reactors.all', { count: tab.count }) : t('web.reactors.kind', { kind: kindName(tab.kind), count: tab.count }));
    const tabId = (kind: string | null) => `reactors-${props.id}-tab-${keyOf(kind) || 'all'}`;

    return (
        <Sheet
            open={open()}
            title={t('web.reactors.title')}
            closeLabel={t('web.close')}
            class="reactors-sheet"
            initialFocus='[role="tab"][aria-selected="true"]'
            finalFocus={props.opener}
            onOpenChange={setOpen}
            onSettled={(o) => {
                if (!o) props.onClosed();
                // Someone quicker than the sheet's opening is among the people already ("Show more" pressed): focus stays there.
                else if (!panel?.contains(document.activeElement)) tablist?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus();
            }}
        >
            <div class="reactors" data-ui="reactors" data-id={props.id}>
                <div class="reactors-tabs" role="tablist" aria-label={t('web.reactors.title')} ref={(el: HTMLDivElement) => (tablist = el)} onKeyDown={onKey}>
                    {/* By kind: the counts may come once the sheet is open, and a tab drawn anew would lose the focus it has. */}
                    <For each={tabs()} keyed={(tab) => tab.kind ?? ''}>
                        {(tab) => (
                            <button
                                type="button"
                                role="tab"
                                id={tabId(tab().kind)}
                                class="button ghost small"
                                data-ui="reactors-tab"
                                data-kind={tab().kind ?? ''}
                                aria-selected={at() === tab().kind ? 'true' : 'false'}
                                aria-controls={`reactors-${props.id}-panel`}
                                tabindex={at() === tab().kind ? 0 : -1}
                                aria-label={tabName(tab())}
                                onClick={() => choose(tab().kind, false)}
                            >
                                <span aria-hidden="true">{tab().kind === null ? t('web.reactors.all_short') : glyph(tab().kind ?? '')}</span>
                                <span class="social-count" aria-hidden="true">
                                    {tab().count}
                                </span>
                            </button>
                        )}
                    </For>
                </div>
                <div class="reactors-panel" role="tabpanel" id={`reactors-${props.id}-panel`} aria-labelledby={tabId(at())} aria-busy={listOf(at()).loading ? 'true' : undefined} ref={(el: HTMLDivElement) => (panel = el)}>
                    <Show when={listOf(at()).loaded && listOf(at()).items.length === 0}>
                        <p class="muted" data-ui="reactors-empty">
                            {t('web.reactors.empty')}
                        </p>
                    </Show>
                    <ul class="reactors-list" data-ui="reactors-list">
                        <For each={listOf(at()).items} keyed={(r) => r.profile.id}>
                            {(r) => (
                                <PersonRow
                                    class="reactor"
                                    ui="reactor"
                                    linkClass="reactor-name"
                                    attrs={{ profile: r().profile.id, kind: r().kind, vtRow: true }}
                                    profile={r().profile}
                                    href={profileHref(r().profile)}
                                    onNavigate={() => setOpen(false)}
                                    trailing={
                                        at() === null ? (
                                            <span class="reactor-kind" role="img" aria-label={kindName(r().kind)} title={kindName(r().kind)}>
                                                {glyph(r().kind)}
                                            </span>
                                        ) : undefined
                                    }
                                />
                            )}
                        </For>
                    </ul>
                    <Show when={listOf(at()).error}>
                        {(e) => (
                            <p class="form-error" role="alert" data-ui="reactors-error">
                                {problemText(e())}
                            </p>
                        )}
                    </Show>
                    <Show when={listOf(at()).error || (listOf(at()).loaded && listOf(at()).next !== null)}>
                        <button type="button" class="button small" data-ui="reactors-more" aria-disabled={listOf(at()).loading ? 'true' : undefined} onClick={() => void load(at(), true)}>
                            {listOf(at()).error ? t('web.retry') : t('web.reactors.more')}
                        </button>
                    </Show>
                </div>
            </div>
        </Sheet>
    );
}
