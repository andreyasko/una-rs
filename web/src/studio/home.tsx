/**
 * Studio's Launcher (`/studio`): operational notices ("Waiting for you"),
 * pinned/featured apps, the auto-categorized App Library across the seven
 * single-word built-in categories plus operator-defined custom categories and
 * Studio-role visibility, launcher customization (category CRUD, drag-and-drop
 * & accessible dropdown app placement, app ordering, Dock featuring), and
 * dashboard widgets (`getDashboard`).
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { catalog, has, t } from '../app/i18n';
import { me } from '../app/session';
import { ChoiceSelect } from '../ui/form-controls';
import { may } from './access';
import { areaPath, type Area } from './areas';
import { CategoryDialog, DeleteCategoryDialog, useStudioRoles, type StudioRole } from './category-dialog';
import { AppBadge, PinIcon, StarIcon } from './icons';
import type { Notices, ResolvedCategory, StudioShell } from './launcher';
import { load, ProblemNote, Waiting, type Loaded } from './load';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus, type Direction } from './reorder';

type Dashboard = Schemas['Dashboard'];

export function Home(props: { shell: StudioShell }): JSX.Element {
    const dashboard = may(me(), 'getDashboard') ? load(() => get<Dashboard>('/admin/dashboard')) : null;
    const canManageCategories = () => may(me(), 'createStudioCategory');
    const studioRoles = canManageCategories() ? useStudioRoles() : null;
    const [category, setCategory] = createSignal<string>('all');
    const [editing, setEditing] = createSignal(false);
    const [catDialog, setCatDialog] = createSignal<ResolvedCategory | 'new' | null>(null);
    const [catDelete, setCatDelete] = createSignal<ResolvedCategory | null>(null);
    const canCustomize = () => may(me(), 'setLauncherOrder') || may(me(), 'featureApp') || canManageCategories();

    const Library = () => (
        <AppLibrary
            shell={props.shell}
            category={category()}
            onCategory={setCategory}
            editing={editing()}
            roles={studioRoles}
            onEditCategory={(c) => setCatDialog(c)}
            onDeleteCategory={(c) => setCatDelete(c)}
        />
    );

    return (
        <>
            <header class="launcher-head">
                <div class="launcher-head-words">
                    <h1>{t('web.studio.area.home')}</h1>
                    <p class="muted">{t('web.studio.area.home.about')}</p>
                </div>
                <Show when={canCustomize()}>
                    <div class="launcher-head-actions">
                        <Show when={editing() && canManageCategories()}>
                            <button
                                type="button"
                                class="button small"
                                data-ui="new-category"
                                onClick={() => setCatDialog('new')}
                            >
                                {t('web.studio.categories.new')}
                            </button>
                        </Show>
                        <button
                            type="button"
                            class={editing() ? 'button primary small' : 'button small'}
                            data-ui="launcher-customize"
                            aria-pressed={editing() ? 'true' : 'false'}
                            onClick={() => setEditing((v) => !v)}
                        >
                            {t(editing() ? 'web.studio.home.customize_done' : 'web.studio.home.customize')}
                        </button>
                    </div>
                </Show>
            </header>

            <Show when={props.shell.notices}>
                {(n) => (
                    <Waiting loaded={n()}>
                        <Attention notices={n().data()!} />
                    </Waiting>
                )}
            </Show>

            {/* Without the site's arrangement, for a viewer it isn't open to, the apps they may open in Studio's own order. */}
            <Show when={props.shell.launcher} fallback={<Library />}>
                {(l) => (
                    <Waiting loaded={l()}>
                        <Library />
                    </Waiting>
                )}
            </Show>

            <Show when={dashboard}>
                {(d) => (
                    <Waiting loaded={d()}>
                        <Glance dashboard={d().data()!} />
                    </Waiting>
                )}
            </Show>

            <Show when={canManageCategories()}>
                <CategoryDialog
                    target={catDialog()}
                    shell={props.shell}
                    roles={studioRoles}
                    onClose={() => setCatDialog(null)}
                />
                <DeleteCategoryDialog
                    target={catDelete()}
                    shell={props.shell}
                    onClose={() => setCatDelete(null)}
                />
            </Show>
        </>
    );
}

function Attention(props: { notices: Notices }): JSX.Element {
    const items = () =>
        (
            [
                ['moderation', props.notices.moderation, '/studio/moderation'],
                ['invite_requests', props.notices.invite_requests, undefined],
                ['failed_jobs', props.notices.failed_jobs, may(me(), 'listJobs') ? '/studio/jobs?status=dead' : undefined],
            ] as const
        ).filter(([, n]) => n > 0);
    return (
        <section class="card" aria-labelledby="attention-title" data-ui="notices">
            <h2 id="attention-title" class="card-title">
                {t('web.studio.home.attention')}
            </h2>
            <Show when={items().length > 0} fallback={<p class="muted" data-ui="notices-none">{t('web.studio.home.nothing_waiting')}</p>}>
                <ul class="stat-row">
                    <For each={items()}>
                        {([name, n, href]) => (
                            <li class="stat" data-ui="notice" data-notice={name}>
                                <Show
                                    when={href}
                                    fallback={
                                        <>
                                            <span class="stat-figure">{n >= 100 ? '99+' : n}</span>
                                            <span class="stat-label">{t(`web.studio.home.notice.${name}`, { count: n })}</span>
                                        </>
                                    }
                                >
                                    {(to) => (
                                        <a class="stat-link" href={to()}>
                                            <span class="stat-figure">{n >= 100 ? '99+' : n}</span>
                                            <span class="stat-label">{t(`web.studio.home.notice.${name}`, { count: n })}</span>
                                        </a>
                                    )}
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </section>
    );
}

function AppLibrary(props: {
    shell: StudioShell;
    category: string;
    onCategory: (cat: string) => void;
    editing: boolean;
    roles: Loaded<StudioRole[]> | null;
    onEditCategory: (cat: ResolvedCategory) => void;
    onDeleteCategory: (cat: ResolvedCategory) => void;
}): JSX.Element {
    const [moving, setMoving] = createSignal<string | null>(null);
    const [dropCat, setDropCat] = createSignal<string | null>(null);
    const allApps = () => props.shell.visibleApps();
    const allCategories = () => props.shell.categories();
    const bookmarks = () => props.shell.bookmarks();
    const featured = () => props.shell.featured();
    const query = () => props.shell.query().trim().toLowerCase();
    const canPin = () => may(me(), 'bookmarkApp');
    const canFeature = () => may(me(), 'featureApp');
    const canOrder = () => may(me(), 'setLauncherOrder');
    const canManageCategories = () => may(me(), 'createStudioCategory');

    const roleTitle = (key: string) => props.roles?.data()?.find((r) => r.key === key)?.title ?? key;

    const isPinned = (a: Area) => featured().includes(a.app) || bookmarks().includes(a.app);

    const pinned = () => [
        ...allApps().filter((a) => featured().includes(a.app)),
        ...allApps().filter((a) => !featured().includes(a.app) && bookmarks().includes(a.app)),
    ];

    const unpinned = () => allApps().filter((a) => !isPinned(a));

    /** Categories that have at least one visible app this operator can open. */
    const activeCategories = () =>
        allCategories().filter((cat) => allApps().some((a) => props.shell.categoryOf(a) === cat.key));

    /** Selected category filter, automatically falling back to 'all' if removed. */
    const selectedCategory = () =>
        props.category === 'all' || allCategories().some((c) => c.key === props.category) ? props.category : 'all';

    /** Filtered apps when searching by query or narrowing to one category. */
    const filtered = () => {
        const q = query();
        const cat = selectedCategory();
        return allApps().filter((a) => {
            const effCat = props.shell.categoryOf(a);
            if (cat !== 'all' && effCat !== cat) return false;
            if (!q) return true;
            const name = t(`web.studio.area.${a.slug}`).toLowerCase();
            const about = t(`web.studio.area.${a.slug}.about`).toLowerCase();
            const catName = effCat ? props.shell.categoryLabel(effCat).toLowerCase() : '';
            return name.includes(q) || about.includes(q) || catName.includes(q) || a.slug.includes(q);
        });
    };

    const groupedRest = () =>
        allCategories()
            .map((cat) => ({ cat, items: unpinned().filter((a) => props.shell.categoryOf(a) === cat.key) }))
            .filter((g) => g.items.length > 0);

    const customizeGroups = () =>
        allCategories().map((cat) => ({
            cat,
            items: allApps().filter((a) => props.shell.categoryOf(a) === cat.key),
        }));

    const categoryChoices = () => allCategories().map((c) => ({ value: c.key, label: c.label }));

    const applyOrder = async (next: Area[], movedApp: string) => {
        const idx = next.findIndex((a) => a.app === movedApp);
        await props.shell.saveOrder(next.map((a) => a.app));
        if (idx >= 0) {
            announce(t('web.studio.move.moved', { position: idx + 1, count: next.length, place: t('web.studio.area.home') }));
            refocus(`app:${movedApp}`);
        }
    };

    const moveByDirection = (app: string, d: Direction) => {
        const list = allApps();
        const at = list.findIndex((a) => a.app === app);
        if (at < 0) return;
        const to = d === 'up' || d === 'prev' ? at - 1 : d === 'down' || d === 'next' ? at + 1 : -1;
        if (to < 0 || to >= list.length) {
            announce(t('web.studio.move.edge'));
            return;
        }
        const next = [...list];
        const [item] = next.splice(at, 1);
        next.splice(to, 0, item!);
        void applyOrder(next, app);
    };

    const dropOntoCategory = (catKey: string) => {
        setDropCat(null);
        const raw = dragged();
        if (!raw || !raw.startsWith('app:')) return;
        const sourceApp = raw.slice(4);
        const area = allApps().find((a) => a.app === sourceApp);
        if (!area || props.shell.categoryOf(area) === catKey) return;
        void props.shell.setAppCategory(area, catKey);
    };

    const dropOntoTile = (targetApp: string, targetCat: string, after: boolean) => {
        setDropCat(null);
        const raw = dragged();
        if (!raw || !raw.startsWith('app:')) return;
        const sourceApp = raw.slice(4);
        if (sourceApp === targetApp) return;
        const list = allApps();
        const sourceArea = list.find((a) => a.app === sourceApp);
        if (!sourceArea) return;
        if (props.shell.categoryOf(sourceArea) !== targetCat && canManageCategories()) {
            void props.shell.setAppCategory(sourceArea, targetCat);
            return;
        }
        const from = list.findIndex((a) => a.app === sourceApp);
        if (from < 0) return;
        const next = [...list];
        const [item] = next.splice(from, 1);
        const dest = next.findIndex((a) => a.app === targetApp);
        if (dest < 0) return;
        next.splice(after ? dest + 1 : dest, 0, item!);
        void applyOrder(next, sourceApp);
    };

    const RoleBadges = (p: { cat: ResolvedCategory }) => (
        <Show when={canManageCategories() && p.cat.visibleToRoles.length > 0}>
            <span
                class="category-roles"
                data-ui="category-roles"
                aria-label={t('web.studio.categories.visible_only', {
                    roles: p.cat.visibleToRoles.map(roleTitle).join(', '),
                })}
            >
                <For each={p.cat.visibleToRoles}>
                    {(r) => (
                        <span class="chip" data-role={r}>
                            {roleTitle(r)}
                        </span>
                    )}
                </For>
            </span>
        </Show>
    );

    const Tile = (p: { area: Area; reorderable?: boolean; categoryKey?: string }) => {
        const name = () => t(`web.studio.area.${p.area.slug}`);
        const onPin = () => bookmarks().includes(p.area.app);
        const onFeature = () => featured().includes(p.area.app);
        const count = () => (p.area.notice ? props.shell.noticeCount(p.area.notice) : 0);
        const itemKey = () => `app:${p.area.app}`;
        const effCat = () => p.categoryKey ?? props.shell.categoryOf(p.area);
        return (
            <li
                class={p.reorderable && canManageCategories() ? 'tile tile-customizing' : 'tile'}
                data-ui="tile"
                data-item={itemKey()}
                data-area={p.area.slug}
                data-category={effCat()}
                onDragOver={
                    p.reorderable
                        ? (e) => {
                              e.preventDefault();
                              if (p.categoryKey) setDropCat(p.categoryKey);
                          }
                        : undefined
                }
                onDrop={
                    p.reorderable
                        ? (e) => {
                              e.preventDefault();
                              e.stopPropagation();
                              dropOntoTile(p.area.app, effCat(), afterHalf(e, e.currentTarget));
                          }
                        : undefined
                }
            >
                <a class="tile-link" href={areaPath(p.area.slug)} data-ui="studio-app" data-area={p.area.slug}>
                    <div class="tile-top">
                        <AppBadge icon={p.area.icon} category={p.area.category} />
                        <Show when={count() > 0}>
                            <span class="badge" aria-hidden="true" data-ui="tile-notice">
                                {count() >= 100 ? '99+' : count()}
                            </span>
                        </Show>
                    </div>
                    <span class="tile-name">{name()}</span>
                    <span class="tile-about muted">{t(`web.studio.area.${p.area.slug}.about`)}</span>
                    <Show when={onFeature()}>
                        <span class="chip accent" data-ui="featured">
                            {t('web.studio.home.featured')}
                        </span>
                    </Show>
                </a>
                <div class="tile-tools">
                    <Show when={p.reorderable && canOrder()}>
                        <MoveHandle
                            id={itemKey()}
                            label={name()}
                            moving={moving() === itemKey()}
                            onPick={(on) => setMoving(on ? itemKey() : null)}
                            onMove={(d) => moveByDirection(p.area.app, d)}
                        />
                    </Show>
                    <Show when={p.reorderable && canFeature()}>
                        <button
                            type="button"
                            class="button ghost icon small"
                            aria-pressed={onFeature() ? 'true' : 'false'}
                            aria-label={t('web.studio.home.feature', { area: name() })}
                            title={t('web.studio.home.feature', { area: name() })}
                            aria-disabled={props.shell.busy() ? 'true' : undefined}
                            data-ui="feature"
                            onClick={() => void props.shell.toggleFeatured(p.area)}
                        >
                            <StarIcon filled={onFeature()} />
                        </button>
                    </Show>
                    <Show when={canPin()}>
                        <button
                            type="button"
                            class="button ghost icon small tile-pin-btn"
                            aria-pressed={onPin() ? 'true' : 'false'}
                            aria-label={t('web.studio.home.pin', { area: name() })}
                            title={t('web.studio.home.pin', { area: name() })}
                            aria-disabled={props.shell.busy() ? 'true' : undefined}
                            data-ui="pin"
                            onClick={() => void props.shell.toggleBookmark(p.area)}
                        >
                            <PinIcon filled={onPin()} />
                        </button>
                    </Show>
                </div>
                <Show when={p.reorderable && canManageCategories()}>
                    <div class="tile-category-bar" data-ui="tile-category" data-area={p.area.slug}>
                        <ChoiceSelect
                            size="mini"
                            choices={categoryChoices()}
                            value={effCat()}
                            disabled={!!props.shell.busy()}
                            busy={props.shell.busy() === `cat:${p.area.app}`}
                            aria={{ 'aria-label': t('web.studio.categories.app_category', { app: name() }) }}
                            onChange={(next) => {
                                if (next) void props.shell.setAppCategory(p.area, next);
                            }}
                        />
                    </div>
                </Show>
            </li>
        );
    };

    const filtering = () => query().length > 0 || selectedCategory() !== 'all';

    return (
        <section class="card launcher-library" aria-labelledby="areas-title" data-ui="launcher">
            <div class="launcher-library-head">
                <h2 id="areas-title" class="card-title">
                    {t('web.studio.home.areas')}
                </h2>
                <Show when={!props.editing && activeCategories().length > 1}>
                    <div class="category-pills" role="group" aria-label={t('web.studio.categories')} data-ui="category-pills">
                        <button
                            type="button"
                            class="button chip small"
                            aria-pressed={selectedCategory() === 'all' ? 'true' : 'false'}
                            data-ui="category-pill"
                            data-category="all"
                            onClick={() => props.onCategory('all')}
                        >
                            {t('web.studio.category.all')}
                        </button>
                        <For each={activeCategories()}>
                            {(cat) => (
                                <button
                                    type="button"
                                    class="button chip small"
                                    aria-pressed={selectedCategory() === cat.key ? 'true' : 'false'}
                                    data-ui="category-pill"
                                    data-category={cat.key}
                                    onClick={() => props.onCategory(cat.key)}
                                >
                                    {cat.label}
                                </button>
                            )}
                        </For>
                    </div>
                </Show>
            </div>

            <Show when={props.editing}>
                <MoveHow />
                <div class="launcher-categories" data-ui="launcher-order">
                    <For each={customizeGroups()}>
                        {({ cat, items }) => (
                            <div
                                class={dropCat() === cat.key ? 'launcher-group drop-target' : 'launcher-group'}
                                data-ui="customize-category"
                                data-category={cat.key}
                                onDragOver={(e) => {
                                    if (!canManageCategories()) return;
                                    e.preventDefault();
                                    setDropCat(cat.key);
                                }}
                                onDragLeave={(e) => {
                                    if (!e.currentTarget.contains(e.relatedTarget as Node | null) && dropCat() === cat.key) {
                                        setDropCat(null);
                                    }
                                }}
                                onDrop={(e) => {
                                    if (!canManageCategories()) return;
                                    e.preventDefault();
                                    dropOntoCategory(cat.key);
                                }}
                            >
                                <div class="category-head">
                                    <h3 class="eyebrow">{cat.label}</h3>
                                    <RoleBadges cat={cat} />
                                    <Show when={canManageCategories()}>
                                        <div class="category-actions">
                                            <button
                                                type="button"
                                                class="button ghost mini"
                                                data-ui="edit-category"
                                                data-category={cat.key}
                                                aria-label={t('web.studio.categories.edit_for', { category: cat.label })}
                                                onClick={() => props.onEditCategory(cat)}
                                            >
                                                {t('web.studio.categories.edit')}
                                            </button>
                                            <Show when={cat.stored}>
                                                <button
                                                    type="button"
                                                    class="button ghost mini"
                                                    data-ui="delete-category"
                                                    data-category={cat.key}
                                                    aria-label={t(
                                                        cat.builtin
                                                            ? 'web.studio.categories.reset_for'
                                                            : 'web.studio.categories.delete_for',
                                                        { category: cat.label },
                                                    )}
                                                    onClick={() => props.onDeleteCategory(cat)}
                                                >
                                                    {t(cat.builtin ? 'web.studio.categories.reset' : 'web.studio.categories.delete')}
                                                </button>
                                            </Show>
                                        </div>
                                    </Show>
                                </div>
                                <Show
                                    when={items.length > 0}
                                    fallback={
                                        <p class="category-drop-empty muted" data-ui="category-empty">
                                            {t('web.studio.categories.drop_hint')}
                                        </p>
                                    }
                                >
                                    <ul class="tiles">
                                        <For each={items}>{(a) => <Tile area={a} reorderable categoryKey={cat.key} />}</For>
                                    </ul>
                                </Show>
                            </div>
                        )}
                    </For>
                </div>
            </Show>

            <Show when={!props.editing && filtering()}>
                <Show
                    when={filtered().length > 0}
                    fallback={
                        <p class="muted" data-ui="launcher-empty">
                            {t('web.studio.home.no_matches')}
                        </p>
                    }
                >
                    <ul class="tiles" data-ui="launcher-filtered">
                        <For each={filtered()}>{(a) => <Tile area={a} />}</For>
                    </ul>
                </Show>
            </Show>

            <Show when={!props.editing && !filtering()}>
                <Show when={pinned().length > 0}>
                    <div class="launcher-group" data-ui="pinned">
                        <h3 class="eyebrow">{t('web.studio.home.pinned')}</h3>
                        <ul class="tiles">
                            <For each={pinned()}>{(a) => <Tile area={a} />}</For>
                        </ul>
                    </div>
                </Show>
                <div class="launcher-categories" data-ui="unpinned">
                    <For each={groupedRest()}>
                        {({ cat, items }) => (
                            <div class="launcher-group" data-ui="category-group" data-category={cat.key}>
                                <div class="category-head">
                                    <h3 class="eyebrow">{cat.label}</h3>
                                    <RoleBadges cat={cat} />
                                </div>
                                <ul class="tiles">
                                    <For each={items}>{(a) => <Tile area={a} />}</For>
                                </ul>
                            </div>
                        )}
                    </For>
                </div>
            </Show>

            <ProblemNote error={props.shell.error()} />
        </section>
    );
}

function Glance(props: { dashboard: Dashboard }): JSX.Element {
    const locale = () => catalog()?.locale ?? 'en';
    const n = (x: number) => new Intl.NumberFormat(locale()).format(x);
    const bytes = (x: number) => {
        const units = ['B', 'KB', 'MB', 'GB', 'TB'];
        let v = x;
        let u = 0;
        while (v >= 1024 && u < units.length - 1) {
            v /= 1024;
            u += 1;
        }
        return `${new Intl.NumberFormat(locale(), { maximumFractionDigits: v < 10 && u > 0 ? 1 : 0 }).format(v)} ${t(`web.studio.unit.${units[u]}`)}`;
    };
    const d = () => props.dashboard;
    const Figures = (p: { title: string; ui: string; items: [string, string][] }) => (
        <section class="card" data-ui={p.ui}>
            <h2 class="card-title">{p.title}</h2>
            <dl class="figures">
                <For each={p.items}>
                    {([label, value]) => (
                        <div>
                            <dt class="muted">{label}</dt>
                            <dd>{value}</dd>
                        </div>
                    )}
                </For>
            </dl>
        </section>
    );
    return (
        <div class="glance" data-ui="dashboard">
            <Figures
                title={t('web.studio.home.people')}
                ui="dashboard-people"
                items={[
                    [t('web.studio.home.accounts'), n(d().users.accounts)],
                    [t('web.studio.home.new_this_week'), n(d().users.new_this_week)],
                    [t('web.studio.home.online'), n(d().users.online)],
                    [t('web.studio.home.active_today'), n(d().users.active_today)],
                ]}
            />
            <Figures
                title={t('web.studio.home.queues')}
                ui="dashboard-queues"
                items={[
                    [t('web.studio.home.jobs_waiting'), n(d().queues.jobs_waiting)],
                    [t('web.studio.home.jobs_running'), n(d().queues.jobs_running)],
                    [t('web.studio.home.jobs_failed'), n(d().queues.jobs_failed)],
                    [t('web.studio.home.events_waiting'), n(d().queues.events_waiting)],
                ]}
            />
            <section class="card" data-ui="dashboard-content">
                <h2 class="card-title">{t('web.studio.home.content')}</h2>
                <Show when={d().content.length > 0} fallback={<p class="muted">{t('web.studio.home.no_content')}</p>}>
                    <ul class="rows">
                        <For each={d().content}>
                            {(c) => (
                                <li class="row">
                                    <span class="grow">{has(`web.studio.kind.${c.kind}`) ? t(`web.studio.kind.${c.kind}`) : c.kind.replace(/_/g, ' ')}</span>
                                    <strong class="num">{n(c.count)}</strong>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
            </section>
            <Figures
                title={t('web.studio.home.storage')}
                ui="dashboard-storage"
                items={[
                    [t('web.studio.home.files_bytes'), bytes(d().storage.files_bytes)],
                    [t('web.studio.home.files'), n(d().storage.files)],
                    [t('web.studio.home.database'), bytes(d().storage.database_bytes)],
                ]}
            />
            <Figures
                title={t('web.studio.home.server')}
                ui="dashboard-server"
                items={[
                    [t('web.studio.home.version'), `una-rs ${d().server.version}`],
                    [t('web.studio.home.database'), d().server.database],
                    [t('web.studio.home.migrations'), n(d().server.migrations)],
                ]}
            />
        </div>
    );
}
