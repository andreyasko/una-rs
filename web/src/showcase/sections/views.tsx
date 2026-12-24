/**
 * A mockup of a section's lists as views (`/ui/views`): one row of views, a Filter and a Display menu, and a changed view
 * that can be reset or saved. Not wired to the server: the rows are sample data that the mockup filters and sorts itself,
 * so the model can be tried before it is built (docs/list-navigation.md is what is built today).
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { wrote } from '../../app/clipboard';
import { notify } from '../../app/notify';
import { Lead } from '../../blocks/subject';
import { ContextArea, ContextMenu, createContextMenu, type MenuEntry } from '../../ui/menu';
import { Prompt } from '../../ui/dialog';
import { Popover } from '../../ui/popover';
import { Segmented } from '../../ui/segmented';
import { Specimen, type SpecimenMeta } from '../specimen';

// ---------- The model ----------

type Who = 'anyone' | 'me' | 'following';
type When = 'any' | 'week' | 'month' | 'year';
type Status = 'any' | 'unanswered' | 'resolved';
type Layout = 'rows' | 'cards';

/** What a view keeps: which items (filters) and how they are shown (display). Every key has a default, so a view names only what it changes. */
type State = { categories: string[]; status: Status; who: Who; when: When; order: string; layout: Layout };
type View = { id: string; name: string; set: Partial<State>; mine?: boolean };
type Viewer = 'guest' | 'member' | 'admin';

type Item = {
    id: string;
    title: string;
    author: string;
    category?: string;
    replies: number;
    score: number;
    views: number;
    /** Days since it was posted, and hours since its last reply. */
    age: number;
    active: number;
    resolved?: boolean;
    mine?: boolean;
    followed?: boolean;
    hue?: number;
};

type Module = {
    id: string;
    title: string;
    cta: string;
    icon: () => JSX.Element;
    base: State;
    views: View[];
    orders: { value: string; label: string }[];
    categories?: string[];
    statuses?: boolean;
    layouts: { value: Layout; label: string }[];
    items: Item[];
};

const WHEN_DAYS: Record<When, number> = { any: Infinity, week: 7, month: 31, year: 366 };
const WHEN_LABEL: Record<When, string> = { any: 'Any time', week: 'This week', month: 'This month', year: 'This year' };
const WHO_LABEL: Record<Who, string> = { anyone: 'Anyone', me: 'Me', following: 'People I follow' };
const STATUS_LABEL: Record<Status, string> = { any: 'Any', unanswered: 'Unanswered', resolved: 'Resolved' };

const resolve = (m: Module, v: View): State => ({ ...m.base, ...v.set });
const same = (a: State, b: State) =>
    a.status === b.status && a.who === b.who && a.when === b.when && a.order === b.order && a.layout === b.layout && [...a.categories].sort().join() === [...b.categories].sort().join();
/** Two states that differ only in layout are the same view: layout is how it looks, not which items or in what order. */
const sameItems = (a: State, b: State) => same({ ...a, layout: b.layout }, b);

function apply(m: Module, s: State): Item[] {
    const sorted = m.items
        .filter((i) => s.categories.length === 0 || (i.category !== undefined && s.categories.includes(i.category)))
        .filter((i) => s.status === 'any' || (s.status === 'unanswered' ? i.replies === 0 : i.resolved))
        .filter((i) => s.who === 'anyone' || (s.who === 'me' ? i.mine : i.followed))
        .filter((i) => i.age <= WHEN_DAYS[s.when]);
    const by: Record<string, (a: Item, b: Item) => number> = {
        activity: (a, b) => a.active - b.active,
        newest: (a, b) => a.age - b.age,
        top: (a, b) => b.score - a.score,
        viewed: (a, b) => b.views - a.views,
    };
    return sorted.sort(by[s.order] ?? by.newest);
}

// ---------- Sample sections ----------

const DiscussionsIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M14 9a2 2 0 0 1-2 2H6l-4 4V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2zM18 9h2a2 2 0 0 1 2 2v11l-4-4h-6a2 2 0 0 1-2-2v-1" />
    </svg>
);
const PhotosIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3z" />
        <circle cx="12" cy="13" r="3" />
    </svg>
);
const FilterIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 6h18M7 12h10M10 18h4" />
    </svg>
);
const DisplayIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M20 7h-9M14 17H5" />
        <circle cx="17" cy="17" r="3" />
        <circle cx="7" cy="7" r="3" />
    </svg>
);
const XIcon = () => (
    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
    </svg>
);
const PersonIcon = () => (
    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2" />
        <circle cx="12" cy="7" r="4" />
    </svg>
);
const PlusIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M12 5v14M5 12h14" />
    </svg>
);
const EditIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" />
    </svg>
);
const LinkIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7" />
    </svg>
);
const CopyIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="9" y="9" width="12" height="12" rx="2" />
        <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
    </svg>
);
const StarIcon = (props: { filled?: boolean }) => (
    <svg viewBox="0 0 24 24" fill={props.filled ? 'currentColor' : 'none'} stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="m12 2 3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1Z" />
    </svg>
);
const TrashIcon = () => (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M3 6h18M8 6V4h8v2M19 6l-1 14H6L5 6" />
    </svg>
);
const MsgIcon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z" />
    </svg>
);

const DISCUSSIONS: Module = {
    id: 'discussions',
    title: 'Discussions',
    cta: 'New discussion',
    icon: DiscussionsIcon,
    base: { categories: [], status: 'any', who: 'anyone', when: 'any', order: 'activity', layout: 'rows' },
    views: [
        { id: 'all', name: 'All', set: {} },
        { id: 'popular', name: 'Popular', set: { order: 'top', when: 'month' } },
        { id: 'unanswered', name: 'Unanswered', set: { status: 'unanswered', order: 'newest' } },
        { id: 'my-help', name: 'My questions', set: { who: 'me', categories: ['Help'], order: 'newest' }, mine: true },
    ],
    orders: [
        { value: 'activity', label: 'Latest activity' },
        { value: 'newest', label: 'Newest' },
        { value: 'top', label: 'Top' },
        { value: 'viewed', label: 'Most viewed' },
    ],
    categories: ['General', 'Help', 'Ideas'],
    statuses: true,
    layouts: [
        { value: 'rows', label: 'Rows' },
        { value: 'cards', label: 'Cards' },
    ],
    items: [
        { id: 'd1', title: 'How do I move my site to a new server?', author: 'Ana', category: 'Help', replies: 0, score: 3, views: 41, age: 1, active: 20, mine: true },
        { id: 'd2', title: 'Dark mode for the member app', author: 'Mira Member', category: 'Ideas', replies: 14, score: 38, views: 620, age: 12, active: 2, followed: true },
        { id: 'd3', title: 'Welcome thread: introduce yourself', author: 'Jon', category: 'General', replies: 52, score: 21, views: 1840, age: 200, active: 1 },
        { id: 'd4', title: 'Uploads fail over 20 MB', author: 'Ana', category: 'Help', replies: 4, score: 9, views: 133, age: 3, active: 5, resolved: true, mine: true },
        { id: 'd5', title: 'Weekly digest emails: what should they hold?', author: 'Mira Member', category: 'Ideas', replies: 0, score: 6, views: 58, age: 2, active: 44, followed: true },
        { id: 'd6', title: 'Show us what you built this month', author: 'Lee', category: 'General', replies: 9, score: 27, views: 402, age: 20, active: 9 },
        { id: 'd7', title: 'Can groups have their own categories?', author: 'Jon', category: 'Help', replies: 0, score: 1, views: 12, age: 0, active: 3 },
        { id: 'd8', title: 'Roadmap for 2027', author: 'Lee', category: 'General', replies: 31, score: 64, views: 2900, age: 60, active: 30, followed: true },
    ],
};

const PHOTOS: Module = {
    id: 'photos',
    title: 'Photos',
    cta: 'New photo',
    icon: PhotosIcon,
    base: { categories: [], status: 'any', who: 'anyone', when: 'any', order: 'newest', layout: 'cards' },
    views: [
        { id: 'all', name: 'All', set: {} },
        { id: 'popular', name: 'Popular', set: { order: 'top', when: 'month' } },
        { id: 'following', name: 'Following', set: { who: 'following' }, mine: true },
    ],
    orders: [
        { value: 'newest', label: 'Newest' },
        { value: 'top', label: 'Top' },
        { value: 'viewed', label: 'Most viewed' },
    ],
    layouts: [
        { value: 'cards', label: 'Grid' },
        { value: 'rows', label: 'List' },
    ],
    items: [
        { id: 'p1', title: 'Harbour at dawn', author: 'Mira Member', replies: 3, score: 44, views: 900, age: 4, active: 4, hue: 205, followed: true },
        { id: 'p2', title: 'Red door', author: 'Ana', replies: 0, score: 5, views: 40, age: 1, active: 1, hue: 8, mine: true },
        { id: 'p3', title: 'Field of rapeseed', author: 'Lee', replies: 8, score: 71, views: 2400, age: 90, active: 90, hue: 52 },
        { id: 'p4', title: 'Fern', author: 'Jon', replies: 1, score: 12, views: 150, age: 9, active: 9, hue: 130 },
        { id: 'p5', title: 'Night tram', author: 'Mira Member', replies: 6, score: 33, views: 1300, age: 25, active: 25, hue: 265, followed: true },
        { id: 'p6', title: 'Market stall', author: 'Ana', replies: 2, score: 18, views: 210, age: 15, active: 15, hue: 28, mine: true },
    ],
};

// ---------- The bar ----------

function Chips<T extends string>(props: { label: string; options: { value: T; label: string }[]; on: (v: T) => boolean; press: (v: T) => void }): JSX.Element {
    return (
        <div class="vm-group" role="group" aria-label={props.label}>
            <span class="vm-group-label">{props.label}</span>
            <div class="vm-chips">
                <For each={props.options}>
                    {(o) => (
                        <button type="button" class="button chip mini" aria-pressed={props.on(o.value) ? 'true' : 'false'} onClick={() => props.press(o.value)}>
                            {o.label}
                        </button>
                    )}
                </For>
            </div>
        </div>
    );
}

function ViewsMock(props: { module: Module }): JSX.Element {
    const m = props.module;
    const [viewer, setViewer] = createSignal<Viewer>('member');
    const [views, setViews] = createSignal<View[]>(m.views);
    const [current, setCurrent] = createSignal('all');
    const [state, setState] = createSignal<State>(resolve(m, m.views[0]!));
    const [name, setName] = createSignal('');
    const [scope, setScope] = createSignal<'me' | 'everyone'>('me');
    /** The dialog a tab's menu opened: what it does, and to which view. */
    const [dialog, setDialog] = createSignal<{ kind: 'edit' | 'duplicate' | 'delete'; view: View; opener: HTMLElement | null } | null>(null);
    let bar: HTMLElement | undefined;
    /** After a dialog, focus goes back to the tab it was opened from, or to the open view's tab when that one went. */
    const focusTab = () => setTimeout(() => bar?.querySelector<HTMLElement>('[data-ui="vm-tab"][aria-current="page"]')?.focus(), 0);
    const [draft, setDraft] = createSignal('');
    const [draftScope, setDraftScope] = createSignal<'me' | 'everyone'>('me');
    const [faves, setFaves] = createSignal<string[]>([]);
    const tabMenu = createContextMenu<View>();
    let closeSave = () => {};

    const shown = createMemo(() => views().filter((v) => !v.mine || viewer() !== 'guest'));
    const site = () => shown().filter((v) => !v.mine);
    const mine = () => shown().filter((v) => v.mine);
    const view = () => views().find((v) => v.id === current()) ?? views()[0]!;
    const changed = () => !same(state(), resolve(m, view()));
    const items = createMemo(() => apply(m, state()));

    /** A change that lands on another view's items and order is that view: the row says so rather than "changed". */
    const change = (patch: Partial<State>) => {
        const next = { ...state(), ...patch };
        setState(next);
        const match = shown().find((v) => sameItems(next, resolve(m, v)));
        if (match && !sameItems(next, resolve(m, view()))) setCurrent(match.id);
    };
    const open = (v: View) => {
        setCurrent(v.id);
        setState(resolve(m, v));
    };
    const reset = () => setState(resolve(m, view()));
    /** What the current state changes from the section's defaults: a view stores only that. */
    const definition = (): Partial<State> => {
        const base = resolve(m, m.views[0]!);
        const set: Partial<State> = {};
        for (const k of Object.keys(base) as (keyof State)[]) if (JSON.stringify(state()[k]) !== JSON.stringify(base[k])) (set as Record<string, unknown>)[k] = state()[k];
        return set;
    };
    /** The views this viewer may rename, update and delete: their own, and an admin's also the section's (All stays). */
    const editable = (v: View) => viewer() !== 'guest' && (v.mine || (viewer() === 'admin' && v.id !== 'all'));
    /** Site views first, then the viewer's own: where a view's tab goes when it is saved or its audience changes. */
    const ordered = (all: View[]) => [...all.filter((x) => !x.mine), ...all.filter((x) => x.mine)];
    const update = () => {
        const set = definition();
        setViews((all) => all.map((v) => (v.id === current() ? { ...v, set } : v)));
    };
    const remove = (id: string) => {
        setViews((all) => all.filter((v) => v.id !== id));
        setFaves((f) => f.filter((x) => x !== id));
        if (current() === id) open(views()[0]!);
    };
    /** What a tab's menu offers for its view: everyone signed in may copy, duplicate and favourite; Edit and Delete are for views they may change. */
    const tabEntries = (v: View): MenuEntry[] => {
        const own = editable(v);
        const fave = faves().includes(v.id);
        return [
            ...(own ? [{ kind: 'action', value: 'edit', label: 'Edit…', icon: EditIcon } as MenuEntry, { kind: 'separator' } as MenuEntry] : []),
            { kind: 'action', value: 'copy', label: 'Copy URL', icon: LinkIcon },
            { kind: 'action', value: 'duplicate', label: 'Duplicate…', icon: CopyIcon },
            { kind: 'separator' },
            { kind: 'action', value: 'favorite', label: fave ? 'Unfavorite' : 'Favorite', icon: () => <StarIcon filled={fave} /> },
            ...(own ? [{ kind: 'separator' } as MenuEntry, { kind: 'action', value: 'delete', label: 'Delete…', icon: TrashIcon, destructive: true } as MenuEntry] : []),
        ];
    };
    const onTabAction = async (value: string, v: View) => {
        if (value === 'copy') {
            const copied = await wrote(navigator.clipboard, location.origin + address(m, v, resolve(m, v)));
            notify(copied ? { kind: 'success', title: 'Link copied' } : { kind: 'error', title: "The link couldn't be copied" });
        } else if (value === 'favorite') setFaves((f) => (f.includes(v.id) ? f.filter((x) => x !== v.id) : [...f, v.id]));
        else if (value === 'edit' || value === 'duplicate' || value === 'delete') {
            setDraft(value === 'duplicate' ? `${v.name} copy` : v.name);
            setDraftScope(v.mine || value === 'duplicate' ? 'me' : 'everyone');
            // Once the menu has closed and handed focus back to the tab, which the dialog then returns to.
            setTimeout(() => setDialog({ kind: value, view: v, opener: document.activeElement as HTMLElement | null }), 0);
        }
    };
    const closeDialog = () => setDialog(null);
    const confirmDialog = () => {
        const d = dialog();
        if (!d) return;
        const n = draft().trim() || d.view.name;
        const mineNow = viewer() !== 'admin' || draftScope() === 'me';
        if (d.kind === 'edit') setViews((all) => ordered(all.map((v) => (v.id === d.view.id ? { ...v, name: n, mine: mineNow } : v))));
        else if (d.kind === 'duplicate') {
            const copy: View = { id: `v${Date.now()}`, name: n, set: { ...d.view.set }, mine: mineNow };
            setViews((all) => ordered([...all, copy]));
            open(copy);
        } else remove(d.view.id);
        closeDialog();
        if (d.kind !== 'edit') focusTab();
    };
    const save = () => {
        const n = name().trim() || 'My view';
        const v: View = { id: `v${Date.now()}`, name: n, set: definition(), mine: viewer() !== 'admin' || scope() === 'me' };
        setViews((all) => ordered([...all, v]));
        setCurrent(v.id);
        setName('');
        closeSave();
    };

    /** What the current state says beyond its view's definition, each one a chip that takes it back. */
    const diffs = createMemo(() => {
        const s = state();
        const d = resolve(m, view());
        const out: { key: string; label: string; undo: () => void }[] = [];
        if (s.categories.join() !== d.categories.join()) out.push({ key: 'cat', label: `Category: ${s.categories.join(', ') || 'Any'}`, undo: () => change({ categories: d.categories }) });
        if (s.status !== d.status) out.push({ key: 'status', label: `Status: ${STATUS_LABEL[s.status]}`, undo: () => change({ status: d.status }) });
        if (s.who !== d.who) out.push({ key: 'who', label: `By: ${WHO_LABEL[s.who]}`, undo: () => change({ who: d.who }) });
        if (s.when !== d.when) out.push({ key: 'when', label: `Posted: ${WHEN_LABEL[s.when]}`, undo: () => change({ when: d.when }) });
        if (s.order !== d.order) out.push({ key: 'order', label: `Order: ${m.orders.find((o) => o.value === s.order)?.label}`, undo: () => change({ order: d.order }) });
        if (s.layout !== d.layout) out.push({ key: 'layout', label: `Layout: ${m.layouts.find((o) => o.value === s.layout)?.label}`, undo: () => change({ layout: d.layout }) });
        return out;
    });
    const filterCount = () => {
        const s = state();
        return (s.categories.length ? 1 : 0) + (s.status !== 'any' ? 1 : 0) + (s.who !== 'anyone' ? 1 : 0) + (s.when !== 'any' ? 1 : 0);
    };

    /** A view's tab: a link that opens it, and, for anyone signed in, a right-click or long press opens its menu. */
    const tab = (v: View) => (
        <ContextArea<View, HTMLAnchorElement>
            menu={tabMenu}
            payload={v}
            disabled={viewer() === 'guest'}
            render={(p) => (
                <a
                    {...p}
                    class="u-tab"
                    data-ui="vm-tab"
                    href={`#${m.id}-${v.id}`}
                    aria-current={current() === v.id ? 'page' : undefined}
                    onClick={(e: MouseEvent) => {
                        e.preventDefault();
                        open(v);
                    }}
                >
                    <Show when={v.mine}>
                        <PersonIcon />
                    </Show>
                    <span>{v.name}</span>
                    <Show when={current() === v.id && changed()}>
                        <span class="vm-dot" aria-label="changed" />
                    </Show>
                </a>
            )}
        />
    );

    return (
        <div class="vm" data-viewer={viewer()}>
            <div class="vm-as">
                <span class="vm-group-label">Seen by</span>
                <Segmented
                    label="Seen by"
                    value={viewer()}
                    options={[
                        { value: 'guest', label: 'Guest' },
                        { value: 'member', label: 'Member' },
                        { value: 'admin', label: 'Admin' },
                    ]}
                    onValueChange={(v) => {
                        setViewer(v as Viewer);
                        if (v === 'guest' && view().mine) open(views()[0]!);
                        if (v === 'guest' && state().who !== 'anyone') change({ who: 'anyone' });
                    }}
                />
            </div>

            <div class="vm-page">
                <header class="page-head">
                    <div class="page-head-row">
                        <div class="page-head-lead">
                            <span class="page-head-icon" aria-hidden="true">
                                {m.icon()}
                            </span>
                            <h1 class="page-head-title">{m.title}</h1>
                        </div>
                        <div class="page-head-actions">
                            <a href={`#${m.id}-new`} class="button small" aria-label={m.cta} onClick={(e) => e.preventDefault()}>
                                <PlusIcon />
                                <span class="page-head-label">{m.cta}</span>
                            </a>
                        </div>
                    </div>
                </header>

                {/* One row: the section's views, then the viewer's own, then the two menus that change what is shown. */}
                <div class="vm-bar">
                    <nav ref={(el: HTMLElement) => (bar = el)} class="u-tabs vm-views" data-variant="capsule" data-size="md" aria-label={`${m.title} views`} data-vt-nav data-vt-indicator="chip">
                        <For each={site()}>{tab}</For>
                        <Show when={mine().length}>
                            <span class="vm-sep" aria-hidden="true" />
                            <For each={mine()}>{tab}</For>
                        </Show>
                    </nav>
                    <div class="vm-menus">
                        <Popover
                            title="Filter"
                            label="Filter"
                            tip="Filter"
                            triggerClass="button small ghost icon vm-menu"
                            trigger={
                                <>
                                    <FilterIcon />
                                    <Show when={filterCount()}>
                                        <span class="vm-count">{filterCount()}</span>
                                    </Show>
                                </>
                            }
                        >
                            <div class="vm-panel">
                                <Show when={m.categories}>
                                    {(cats) => (
                                        <Chips
                                            label="Category"
                                            options={cats().map((c) => ({ value: c, label: c }))}
                                            on={(c) => state().categories.includes(c)}
                                            press={(c) => change({ categories: state().categories.includes(c) ? state().categories.filter((x) => x !== c) : [...state().categories, c] })}
                                        />
                                    )}
                                </Show>
                                <Show when={m.statuses}>
                                    <Chips<Status> label="Status" options={(['any', 'unanswered', 'resolved'] as Status[]).map((s) => ({ value: s, label: STATUS_LABEL[s] }))} on={(s) => state().status === s} press={(s) => change({ status: s })} />
                                </Show>
                                <Chips<When> label="Posted" options={(['any', 'week', 'month', 'year'] as When[]).map((w) => ({ value: w, label: WHEN_LABEL[w] }))} on={(w) => state().when === w} press={(w) => change({ when: w })} />
                                <Show when={viewer() !== 'guest'} fallback={<p class="vm-note">Signed in, this also has By: me, people I follow.</p>}>
                                    <Chips<Who> label="By" options={(['anyone', 'me', 'following'] as Who[]).map((w) => ({ value: w, label: WHO_LABEL[w] }))} on={(w) => state().who === w} press={(w) => change({ who: w })} />
                                </Show>
                            </div>
                        </Popover>
                        <Popover
                            title="Display"
                            label="Display"
                            tip="Display"
                            triggerClass="button small ghost icon vm-menu"
                            trigger={<DisplayIcon />}
                        >
                            <div class="vm-panel">
                                <Chips label="Order" options={m.orders} on={(o) => state().order === o} press={(o) => change({ order: o })} />
                                <Chips<Layout> label="Layout" options={m.layouts} on={(l) => state().layout === l} press={(l) => change({ layout: l })} />
                            </div>
                        </Popover>
                    </div>
                </div>

                {/* Only when the view was changed: what changed, each undone on its own, and the way to keep it. */}
                <Show when={changed()}>
                    <div class="vm-changes" role="status">
                        <For each={diffs()}>
                            {(d) => (
                                <button type="button" class="button chip mini vm-diff" aria-label={`Remove ${d.label}`} onClick={d.undo}>
                                    <span>{d.label}</span>
                                    <XIcon />
                                </button>
                            )}
                        </For>
                        <span class="vm-grow" />
                        <button type="button" class="button ghost mini" onClick={reset}>
                            Reset
                        </button>
                        <Show when={viewer() !== 'guest'} fallback={<span class="vm-note">Sign in to save this view</span>}>
                            <Show when={editable(view())}>
                                <button type="button" class="button mini primary" data-ui="vm-update" onClick={update}>
                                    Update view
                                </button>
                            </Show>
                            <Popover
                                title={editable(view()) ? 'Save as a new view' : 'Save view'}
                                triggerClass={editable(view()) ? 'button mini ghost' : 'button mini primary'}
                                ui="vm-save"
                                wide
                                trigger={<span>{editable(view()) ? 'Save as new' : 'Save view'}</span>}
                                api={(a) => (closeSave = a.close)}
                            >
                                <div class="vm-panel">
                                    <label class="vm-group">
                                        <span class="vm-group-label">Name</span>
                                        <input
                                            class="ui-input small"
                                            value={name()}
                                            placeholder="e.g. Unanswered help"
                                            onInput={(e) => setName(e.currentTarget.value)}
                                            onKeyDown={(e) => {
                                                if (e.key === 'Enter') save();
                                            }}
                                        />
                                    </label>
                                    <Show when={viewer() === 'admin'} fallback={<p class="vm-note">Saved for you: it shows after the section's views, on every device.</p>}>
                                        <Chips<'me' | 'everyone'>
                                            label="Who sees it"
                                            options={[
                                                { value: 'me', label: 'Only me' },
                                                { value: 'everyone', label: 'Everyone, as a tab' },
                                            ]}
                                            on={(s) => scope() === s}
                                            press={setScope}
                                        />
                                        <p class="vm-note">Everyone: the section gets a page and a tab for it, which Studio lists with the others.</p>
                                    </Show>
                                    <div class="vm-actions">
                                        <button type="button" class="button small primary" onClick={save}>
                                            Save
                                        </button>
                                    </div>
                                </div>
                            </Popover>
                        </Show>
                    </div>
                </Show>

                <p class="vm-address">
                    <span class="vm-group-label">Address</span> <code>{address(m, view(), state())}</code>
                </p>
                <Show when={viewer() !== 'guest' && faves().length}>
                    <p class="vm-address" data-ui="vm-faves">
                        <span class="vm-group-label">Sidebar favorites</span>{' '}
                        <For each={views().filter((v) => faves().includes(v.id))}>
                            {(v) => (
                                <a
                                    href={`#${m.id}-${v.id}`}
                                    onClick={(e) => {
                                        e.preventDefault();
                                        open(v);
                                    }}
                                >
                                    {m.title} · {v.name}
                                </a>
                            )}
                        </For>
                    </p>
                </Show>

                <ContextMenu menu={tabMenu} entries={tabEntries} onAction={onTabAction} pendingLabel="Working…" />
                <Show when={dialog()}>
                    {(d) => (
                        <Prompt
                            open
                            title={d().kind === 'edit' ? 'Edit view' : d().kind === 'duplicate' ? `Duplicate “${d().view.name}”` : `Delete “${d().view.name}”?`}
                            description={
                                d().kind === 'delete'
                                    ? d().view.mine
                                        ? 'It goes from your views on every device. Its address stops working.'
                                        : 'Its tab and page go for everyone. Their own copies stay.'
                                    : d().kind === 'duplicate'
                                      ? 'A new view of your own, showing what this one shows.'
                                      : undefined
                            }
                            closeLabel="Close"
                            initialFocus={d().kind === 'delete' ? '[data-ui="vm-dialog-cancel"]' : undefined}
                            finalFocus={d().opener}
                            onDismiss={closeDialog}
                        >
                            <div class="vm-panel" data-ui="vm-dialog">
                                <Show when={d().kind !== 'delete'}>
                                    <label class="vm-group">
                                        <span class="vm-group-label">Name</span>
                                        <input
                                            class="ui-input"
                                            value={draft()}
                                            onInput={(e) => setDraft(e.currentTarget.value)}
                                            onKeyDown={(e) => {
                                                if (e.key === 'Enter') confirmDialog();
                                            }}
                                        />
                                    </label>
                                    <Show when={viewer() === 'admin' && d().view.id !== 'all'}>
                                        <Chips<'me' | 'everyone'>
                                            label="Who sees it"
                                            options={[
                                                { value: 'me', label: 'Only me' },
                                                { value: 'everyone', label: 'Everyone, as a tab' },
                                            ]}
                                            on={(x) => draftScope() === x}
                                            press={setDraftScope}
                                        />
                                    </Show>
                                    <Show when={d().kind === 'edit'}>
                                        <p class="vm-note">To change what it shows, open it, change Filter or Display, then Update view.</p>
                                    </Show>
                                </Show>
                                <div class="vm-actions">
                                    <button type="button" class="button" data-ui="vm-dialog-cancel" onClick={closeDialog}>
                                        Cancel
                                    </button>
                                    <button type="button" class={d().kind === 'delete' ? 'button danger' : 'button primary'} data-ui="vm-dialog-confirm" onClick={confirmDialog}>
                                        {d().kind === 'edit' ? 'Save' : d().kind === 'duplicate' ? 'Duplicate' : 'Delete'}
                                    </button>
                                </div>
                            </div>
                        </Prompt>
                    )}
                </Show>

                <Show when={items().length} fallback={<p class="vm-empty">Nothing matches this view.</p>}>
                    <Show when={state().layout === 'rows'} fallback={<Cards module={m} items={items()} />}>
                        <Rows module={m} items={items()} />
                    </Show>
                </Show>
            </div>
        </div>
    );
}

/** The view's own path, and what was changed in its query: a link opens the same list, and a guest's copy is the plain path. */
function address(m: Module, v: View, s: State): string {
    const d = resolve(m, v);
    const q: string[] = [];
    if (s.categories.join() !== d.categories.join()) q.push(`category=${s.categories.join(',').toLowerCase() || 'any'}`);
    if (s.status !== d.status) q.push(`status=${s.status}`);
    if (s.who !== d.who) q.push(`by=${s.who}`);
    if (s.when !== d.when) q.push(`posted=${s.when}`);
    if (s.order !== d.order) q.push(`sort=${s.order}`);
    if (s.layout !== d.layout) q.push(`layout=${s.layout}`);
    const path = v.id === 'all' ? `/${m.id}` : v.mine ? `/${m.id}/views/${v.id}` : `/${m.id}/${v.id}`;
    return q.length ? `${path}?${q.join('&')}` : path;
}

const ago = (days: number) => (days === 0 ? 'today' : days === 1 ? 'yesterday' : days < 31 ? `${days} days ago` : `${Math.round(days / 30)} mo. ago`);

function Rows(props: { module: Module; items: Item[] }): JSX.Element {
    return (
        <section class="block block-discussion_list vm-list">
            <ol class="discussion-rows">
                <For each={props.items}>
                    {(i) => (
                        <li>
                            <article class="item discussion discussion-row">
                                <div class="discussion-row-main">
                                    <Show
                                        when={i.hue !== undefined}
                                        fallback={
                                            <span class="discussion-row-avatar">
                                                <span class="avatar-monogram mini" aria-hidden="true">
                                                    {i.author[0]}
                                                </span>
                                            </span>
                                        }
                                    >
                                        <span class="vm-thumb" style={{ background: `oklch(0.7 0.12 ${i.hue})` }} aria-hidden="true" />
                                    </Show>
                                    <div class="discussion-row-body">
                                        <div class="discussion-row-top">
                                            <Show when={i.category}>
                                                <span class="u-pill">{i.category}</span>
                                            </Show>
                                            <h3 class="discussion-row-title">
                                                <a href={`#${i.id}`} onClick={(e) => e.preventDefault()}>
                                                    {i.title}
                                                </a>
                                            </h3>
                                        </div>
                                        <div class="discussion-row-meta">
                                            <span class="author">{i.author}</span>
                                            <span>{ago(i.age)}</span>
                                            <span class="content-card-stat">
                                                <MsgIcon />
                                                <span class="num">{i.replies}</span>
                                            </span>
                                            <span>{i.score} votes</span>
                                            <span>{i.views} views</span>
                                        </div>
                                    </div>
                                </div>
                            </article>
                        </li>
                    )}
                </For>
            </ol>
        </section>
    );
}

function Cards(props: { module: Module; items: Item[] }): JSX.Element {
    return (
        <section class="block vm-list" data-surface="canvas">
            <ul class="card-grid">
                <For each={props.items}>
                    {(i) => (
                        <li>
                            <article class="item u-card content-card">
                                <Show when={i.hue !== undefined}>
                                    <span class="content-card-media u-media-well vm-well" style={{ background: `oklch(0.7 0.12 ${i.hue})` }} aria-hidden="true" />
                                </Show>
                                <div class="content-card-body">
                                    <Show when={i.category}>
                                        <span class="u-pill">{i.category}</span>
                                    </Show>
                                    <h3 class="content-card-title">
                                        <a href={`#${i.id}`} onClick={(e) => e.preventDefault()}>
                                            {i.title}
                                        </a>
                                    </h3>
                                </div>
                                <div class="content-card-foot">
                                    <span class="content-card-author">
                                        <span class="avatar-monogram mini" aria-hidden="true">
                                            {i.author[0]}
                                        </span>
                                        <span class="author">{i.author}</span>
                                        <span>{ago(i.age)}</span>
                                    </span>
                                </div>
                            </article>
                        </li>
                    )}
                </For>
            </ul>
        </section>
    );
}

// ---------- Every section ----------

const TABLE: { section: string; views: string; filter: string; display: string }[] = [
    { section: 'Discussions', views: 'All · Popular (Top, this month) · Unanswered (no replies, newest)', filter: 'Category · Status · Posted · By', display: 'Latest activity, Newest, Top, Most viewed · Rows or cards' },
    { section: 'Posts', views: 'All · Popular (Top, this month) · Featured', filter: 'Category · Posted · By', display: 'Newest, Recently updated, Top, Most viewed · Cards or rows' },
    { section: 'Photos, Videos', views: 'All · Popular (Top, this month)', filter: 'Posted · By · Album', display: 'Newest, Top, Most viewed · Grid or list' },
    { section: 'Albums, Files', views: 'All · Popular (Top, this month)', filter: 'Posted · By', display: 'Newest, Recently updated, Top, Most viewed · Grid or list' },
    { section: 'Events', views: 'Upcoming · Past', filter: 'When (this week, this month, a date) · Going', display: 'Soonest or latest first · List or calendar' },
    { section: 'Groups, People', views: 'All · Featured · Groups: Yours', filter: 'Type · Joined or following', display: 'Largest, Newest, Recently active · Grid or list' },
];

function Model(): JSX.Element {
    return (
        <div class="vm-model">
            <ul class="vm-rules">
                <li>
                    <strong>A view</strong> is a name and a stored filter plus order. The section's views come from the module and are pages Studio manages (as tabs are now). A member's own views follow them,
                    marked with a person.
                </li>
                <li>
                    <strong>Filter</strong> chooses which items; <strong>Display</strong> chooses the order and the layout. They are menus at the end of the row, not more rows: nothing else on the page
                    sorts or filters the list. The Categories block leaves the default page; a site can still place it, as a shortcut into Filter's category.
                </li>
                <li>
                    <strong>A change shows</strong> as chips under the row, each removable, with Reset and Save view. A change that lands on another view's definition selects that view (All, then
                    Top and This month, is Popular).
                </li>
                <li>
                    <strong>The address</strong> is the view's path plus what was changed, so links, Back and guests' cached pages work as today. Layout is the viewer's choice and is kept per
                    view, not shared in links.
                </li>
                <li>
                    <strong>Each tab has its own menu</strong>: right-click it, long-press it on a phone, or focus it and press Shift+F10. Edit… (name, and for an admin who sees it) and
                    Delete… are on views the viewer may change: their own, and for an admin the section's, except All. Copy URL, Duplicate… (a view of your own to start from) and Favorite
                    (a link in the sidebar) are on every view. A changed view of your own offers Update view beside Save as new.
                </li>
            </ul>
            <table class="vm-table">
                <thead>
                    <tr>
                        <th scope="col">Section</th>
                        <th scope="col">Its views</th>
                        <th scope="col">Filter</th>
                        <th scope="col">Display</th>
                    </tr>
                </thead>
                <tbody>
                    <For each={TABLE}>
                        {(r) => (
                            <tr>
                                <th scope="row">{r.section}</th>
                                <td>{r.views}</td>
                                <td>{r.filter}</td>
                                <td>{r.display}</td>
                            </tr>
                        )}
                    </For>
                </tbody>
            </table>
        </div>
    );
}

/** The parts of a page about someone or something, as `PageHeader` and `Lead` draw them, at both of the header's sizes. */
const CONTEXTS: { kind: 'profile' | 'group' | 'event'; name: string; starts?: { month: string; day: string }; facts: string[]; action: string; tabs: string[] }[] = [
    { kind: 'profile', name: 'Mira Member', facts: ['@mira', '248 followers'], action: 'Follow', tabs: ['Timeline', 'About', 'Content'] },
    { kind: 'group', name: 'Friday readers', facts: ['Public group', '64 members', 'Admin'], action: 'Invite', tabs: ['Timeline', 'About', 'Members', 'Recipes'] },
    { kind: 'event', name: 'Autumn walk', starts: { month: 'Oct', day: '14' }, facts: ['Oct 14, 6:00 PM', 'The hall', 'Going: 12'], action: 'Event chat', tabs: ['Details', 'Attendees', 'Comments'] },
];

function ContextHeaders(): JSX.Element {
    return (
        <div class="vm-model">
            <For each={CONTEXTS}>
                {(c) => (
                    <For each={[false, true]}>
                        {(compact) => (
                            <header class="page-head vm-context" data-subject={c.kind} data-compact={compact ? '' : undefined}>
                                <div class="page-head-row">
                                    <Lead kind={c.kind} name={c.name} starts={c.starts} level={3}>
                                        <For each={c.facts}>{(fact) => <span>{fact}</span>}</For>
                                    </Lead>
                                    <div class="page-head-actions">
                                        <button type="button" class={`button ${compact ? 'mini' : 'small'}`}>
                                            {c.action}
                                        </button>
                                    </div>
                                </div>
                                <nav class="page-head-tabs" data-vt-indicator="none" data-variant="capsule" data-size={compact ? 'sm' : 'md'} aria-label={`${c.name}, ${compact ? 'compact' : 'full size'}`}>
                                    <div class="u-tabs" data-variant="capsule" data-size={compact ? 'sm' : 'md'}>
                                        <For each={c.tabs}>
                                            {(name, i) => (
                                                <a class="u-tab" href="#views-context-header" aria-current={i() === 0 ? 'page' : undefined}>
                                                    <span>{name}</span>
                                                </a>
                                            )}
                                        </For>
                                    </div>
                                </nav>
                            </header>
                        )}
                    </For>
                )}
            </For>
        </div>
    );
}

export const VIEW_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'views-context-header',
        section: 'views',
        title: "A context's header",
        description: 'A person, a group and an event have one header: the picture (an event’s day), the name and a line of facts, the actions, and the sections as capsules over a line. Full size, and compact as it is once scrolled.',
        source: 'web/src/blocks/subject.tsx',
        tags: ['header', 'profile', 'group', 'event', 'tabs'],
        render: () => (
            <Specimen id="views-context-header" title="A context's header" description="The same header for a person, an organization, a group and an event, full size and compact." source="web/src/blocks/subject.tsx" tags={['header']}>
                <ContextHeaders />
            </Specimen>
        ),
    },
    {
        id: 'views-model',
        section: 'views',
        title: 'Views: the model',
        description: "One row of views, Filter and Display menus at its end, and a changed view that can be reset or saved. The table is every section's set.",
        source: 'mockup',
        tags: ['views', 'filter', 'display', 'navigation'],
        render: () => (
            <Specimen id="views-model" title="Views: the model" description="What replaces tabs plus order chips plus the categories block." source="mockup" tags={['views']}>
                <Model />
            </Specimen>
        ),
    },
    {
        id: 'views-discussions',
        section: 'views',
        title: 'Discussions as views',
        description: 'Try: Popular, then Filter → Category Help; Display → Newest; Save view. Or All, then Display → Top and Filter → This month: the row moves to Popular.',
        source: 'mockup',
        tags: ['views', 'discussions'],
        render: () => (
            <Specimen
                id="views-discussions"
                title="Discussions as views"
                description="Try: Popular, then Filter → Category Help; Display → Newest; Save view. Or from All, Display → Top and Filter → This month: the row moves to Popular, since that is what Popular is."
                source="mockup"
                tags={['views', 'discussions']}
            >
                <ViewsMock module={DISCUSSIONS} />
            </Specimen>
        ),
    },
    {
        id: 'views-photos',
        section: 'views',
        title: 'Photos as views',
        description: 'The same bar with what photos have: no categories or status, a grid by default.',
        source: 'mockup',
        tags: ['views', 'photos'],
        render: () => (
            <Specimen id="views-photos" title="Photos as views" description="The same bar with what photos have: no categories or status, a grid by default, and a member's Following view." source="mockup" tags={['views', 'photos']}>
                <ViewsMock module={PHOTOS} />
            </Specimen>
        ),
    },
];
