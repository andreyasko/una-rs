/**
 * Studio > Pages and menus > Menus (`listMenus`, `putMenu`, `deleteMenu`).
 *
 * The list names each menu with how many items it has, and makes a new one
 * (saved with its first Save). A menu's editor at
 * `/studio/pages/menu/<name>` has its items in order, one level of
 * sub-items under each, moved by reorder.tsx's three ways: up and down
 * among their neighbours, right to go under the item above, left to come
 * back out. Each item has its label (or a catalog key), its icon, where it
 * leads (a page of the site, another site, an action of the app, or no
 * link: words, the copyright line, the UNA logo), who sees it, its
 * platforms and the screens it is hidden on, and whether it shows. Saved
 * whole, as `putMenu` takes it; una-rs's errors show at the item and the
 * field they name (`items[1].children[0].target`). Unsaved changes are
 * guarded when leaving (unsaved.ts).
 *
 * A menu a list uses for its rows (`profile_row`, `group_row`: the
 * `menus` of `listRowActions`) holds actions instead (docs/web-frame.md,
 * "Row actions"): its items are picked from the actions modules declared
 * for its rows (`row_action.<name>` names each, `.help` says what it
 * does), each once, in the order the rows show them, without sub-items;
 * each has who sees it and whether it shows. Emptied, the rows offer
 * nothing.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import { useNavigate } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { send } from '../app/send';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText } from '../app/problems';
import { me } from '../app/session';
import { ChoiceControl, ChoiceSelect } from '../ui/form-controls';
import { may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting } from './load';
import { PlainField, PlatformPicker, RolePicker, ScreenPicker, useRoles, worded } from './pickers';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus, type Direction } from './reorder';
import { useUnsaved } from './unsaved';

type MenuDef = Schemas['MenuDefinition'];
type Catalog = Schemas['RowActionCatalog'];
type ActionInfo = Schemas['RowActionInfo'];
type Link = Schemas['LinkInput'];
type Target = Schemas['Target'];
type Action = Schemas['Action'];
type Emphasis = Schemas['MenuItemEmphasis'];

const ACTIONS: Action[] = ['sign_in', 'sign_up', 'sign_out', 'switch_profile', 'compose', 'studio', 'profile', 'switch_language'];
const TARGETS = ['route', 'url', 'action', 'text', 'copyright', 'powered_by'] as const;
const EMPHASES: Emphasis[] = ['default', 'primary', 'icon', 'overflow'];

const countItems = (m: MenuDef) => m.items.reduce((n, i) => n + 1 + (i.children?.length ?? 0), 0);

export function MenuList(): JSX.Element {
    const menus = load(() => get<MenuDef[]>('/admin/layout/menus'));
    // Row menus come first, then the site's menus of links.
    const sorted = () => [...(menus.data() ?? [])].sort((a, b) => (a.kind === b.kind ? a.name.localeCompare(b.name) : a.kind === 'actions' ? -1 : 1));
    const navigate = useNavigate();
    const [adding, setAdding] = createSignal(false);
    const [local, setLocal] = createSignal<string | null>(null);
    return (
        <Waiting loaded={menus}>
            <div class="stack" data-ui="menu-list">
                <div class="toolbar">
                    <p class="muted grow">{t('web.studio.menus.about')}</p>
                    <Show when={may(me(), 'putMenu')}>
                        <button type="button" class="button primary small" data-ui="menu-new" onClick={() => setAdding(true)}>
                            {t('web.studio.menus.new')}
                        </button>
                    </Show>
                </div>
                <ul class="rows menu-rows">
                    <For each={sorted()}>
                        {(m) => (
                            <li class="row" data-ui="menu" data-menu={m.name} data-kind={m.kind}>
                                <a href={`/studio/pages/menu/${encodeURIComponent(m.name)}`} data-ui="menu-link">
                                    <code>{m.name}</code>
                                </a>
                                <Show when={m.kind === 'actions'}>
                                    <span class="chip" data-ui="menu-kind">
                                        {t('web.studio.menus.kind.actions')}
                                    </span>
                                </Show>
                                <span class="muted">{m.kind === 'actions' ? t('web.studio.menus.actions_count', { count: m.items.length }) : t('web.studio.menus.items', { count: countItems(m) })}</span>
                            </li>
                        )}
                    </For>
                </ul>
            </div>
            <FormDialog
                open={adding()}
                title={t('web.studio.menus.new')}
                description={t('web.studio.menus.new_about')}
                submit={t('web.studio.menus.open_new')}
                busy={false}
                error={null}
                onSubmit={(form) => {
                    const name = String(form.get('name') ?? '').trim();
                    if (!/^[a-z0-9_]{1,48}$/.test(name)) {
                        setLocal(t('problem.invalid_name'));
                        return focusInvalid('menu-new-form');
                    }
                    setAdding(false);
                    navigate(`/studio/pages/menu/${name}`);
                }}
                onClose={() => (setAdding(false), setLocal(null))}
                ui="menu-new-form"
            >
                <TextField name="name" label={t('web.studio.menus.name')} help={t('web.studio.menus.name_help')} required maxlength={48} error={local()} />
            </FormDialog>
        </Waiting>
    );
}

/** An item being edited, with a key of its own kept while it moves, and its sub-items. */
type Item = { key: string; link: Link; children: { key: string; link: Link }[] };
let fresh = 0;
const itemsOf = (m: MenuDef | undefined): Item[] =>
    (m?.items ?? []).map(({ children, ...link }) => ({ key: `i${++fresh}`, link, children: (children ?? []).map((c) => ({ key: `i${++fresh}`, link: c })) }));
const inputOf = (items: Item[]): Schemas['MenuInput'] => ({ items: items.map((i) => ({ ...i.link, children: i.children.map((c) => c.link) })) });

export function MenuEditor(props: { name: string }): JSX.Element {
    const menus = load(() => Promise.all([get<MenuDef[]>('/admin/layout/menus'), get<Catalog>('/admin/layout/row-actions')]));
    return (
        <Waiting loaded={menus}>
            <For each={[menus.data()!]}>{([all, catalog]) => <Editor name={props.name} menu={all.find((m) => m.name === props.name)} catalog={catalog} />}</For>
        </Waiting>
    );
}

/** The actions an action menu picks from: those declared for its rows. */
const actionsFor = (catalog: Catalog, name: string): ActionInfo[] | null => {
    const menu = catalog.menus.find((m) => m.name === name);
    // Of its subject, those that show in a list that uses the menu (una-rs's `RowMenuSpec::takes`).
    const shows = (a: ActionInfo) => !menu?.lists?.length || !a.lists.length || a.lists.some((l) => menu.lists.includes(l));
    return menu ? catalog.actions.filter((a) => a.subject === menu.subject && shows(a)) : null;
};
const actionOf = (link: Link): string | null => (link.target.type === 'row_action' ? link.target.action : null);
/** An action menu's item for `action`, worded by the catalog as una-rs words it on rows, keeping who sees `from`, where and whether. */
const actionLink = (action: string, from?: Link): Link => ({
    label: (has(`row_action.${action}`) ? t(`row_action.${action}`) : action).slice(0, 100),
    label_key: `row_action.${action}`,
    icon: null,
    target: { type: 'row_action', action },
    visible_to: from?.visible_to ?? null,
    platforms: from?.platforms ?? null,
    hidden_on: from?.hidden_on ?? [],
    enabled: from?.enabled ?? true,
});

function Editor(props: { name: string; menu: MenuDef | undefined; catalog: Catalog }): JSX.Element {
    const navigate = useNavigate();
    const roles = useRoles();
    const [items, setItems] = createSignal<Item[]>(itemsOf(props.menu));
    const [saved, setSaved] = createSignal(JSON.stringify(inputOf(items())));
    const [exists, setExists] = createSignal(!!props.menu);
    const [open, setOpen] = createSignal<string | null>(null);
    const [moving, setMoving] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [sent, setSent] = createSignal<Record<string, string>>({});
    const [deleting, setDeleting] = createSignal(false);
    const [deleteBusy, setDeleteBusy] = createSignal(false);
    const changed = () => JSON.stringify(inputOf(items())) !== saved() || !exists();
    useUnsaved(() => JSON.stringify(inputOf(items())) !== saved());
    const editable = () => may(me(), 'putMenu');
    /**
     * For a row menu, the actions its rows can offer; `null` for a menu of links. An action menu this site's modules
     * don't declare (its module isn't in the build) offers none, and is never edited as links.
     */
    const choices = actionsFor(props.catalog, props.name) ?? (props.menu?.kind === 'actions' ? [] : null);
    const unused = () => (choices ?? []).filter((a) => !items().some((i) => actionOf(i.link) === a.name));
    /** Where each item is: its list (top level, or under a parent) and its place there. */
    const where = (key: string) => {
        const all = items();
        const top = all.findIndex((i) => i.key === key);
        if (top >= 0) return { parent: null as number | null, index: top };
        for (let p = 0; p < all.length; p++) {
            const c = all[p].children.findIndex((x) => x.key === key);
            if (c >= 0) return { parent: p, index: c };
        }
        return null;
    };
    const linkOf = (key: string) => {
        const w = where(key);
        if (!w) return null;
        return w.parent === null ? items()[w.index].link : items()[w.parent].children[w.index].link;
    };
    const setLink = (key: string, change: Partial<Link>) =>
        setItems(items().map((i) => (i.key === key ? { ...i, link: { ...i.link, ...change } } : { ...i, children: i.children.map((c) => (c.key === key ? { ...c, link: { ...c.link, ...change } } : c)) })));
    const nameOf = (link: Link) => {
        const action = actionOf(link);
        return action ? (has(`row_action.${action}`) ? t(`row_action.${action}`) : action) : worded(link.label, link.label_key) || t('web.studio.menus.unnamed');
    };
    /** Takes an item out (with its sub-items) and answers it. */
    const take = (all: Item[], key: string): { item: Item; rest: Item[] } | null => {
        const top = all.find((i) => i.key === key);
        if (top) return { item: top, rest: all.filter((i) => i !== top) };
        for (const p of all) {
            const c = p.children.find((x) => x.key === key);
            if (c) return { item: { ...c, children: [] }, rest: all.map((i) => (i === p ? { ...i, children: i.children.filter((x) => x !== c) } : i)) };
        }
        return null;
    };
    /** Puts an item at `index` of the top level, or of `parent`'s sub-items (only an item without its own). */
    const put = (key: string, parent: string | null, index: number) => {
        const taken = take(items(), key);
        if (!taken) return;
        let rest = taken.rest;
        if (parent === null) {
            const at = Math.max(0, Math.min(rest.length, index));
            rest = [...rest.slice(0, at), taken.item, ...rest.slice(at)];
            announce(t('web.studio.move.moved', { position: at + 1, count: rest.length, place: t('web.studio.menus.top') }));
        } else {
            if (taken.item.children.length > 0) return announce(t('web.studio.menus.one_level'));
            const p = rest.find((i) => i.key === parent);
            if (!p) return;
            const at = Math.max(0, Math.min(p.children.length, index));
            const children = [...p.children.slice(0, at), { key: taken.item.key, link: taken.item.link }, ...p.children.slice(at)];
            rest = rest.map((i) => (i === p ? { ...i, children } : i));
            announce(t('web.studio.move.moved', { position: at + 1, count: children.length, place: t('web.studio.menus.under', { item: nameOf(p.link) }) }));
        }
        setItems(rest);
        refocus(`item-${key}`);
    };
    const step = (key: string, d: Direction) => {
        const w = where(key);
        if (!w) return;
        const all = items();
        if (w.parent === null) {
            if (d === 'up' && w.index > 0) put(key, null, w.index - 1);
            else if (d === 'down' && w.index < all.length - 1) put(key, null, w.index + 1);
            // Under the item above, as its last sub-item.
            else if (d === 'next' && w.index > 0) put(key, all[w.index - 1].key, all[w.index - 1].children.length);
            else announce(t('web.studio.move.edge'));
        } else {
            const parent = all[w.parent];
            if (d === 'up' && w.index > 0) put(key, parent.key, w.index - 1);
            else if (d === 'down' && w.index < parent.children.length - 1) put(key, parent.key, w.index + 1);
            // Out, after its parent.
            else if (d === 'prev') put(key, null, w.parent + 1);
            else announce(t('web.studio.move.edge'));
        }
    };
    const errorsOf = (key: string) => {
        const e = error();
        const path = sent()[key];
        if (!(e instanceof Problem) || !path) return [];
        return e.errors.filter((x) => x.field.startsWith(`${path}.`) && !x.field.slice(path.length + 1).startsWith('children')).map((x) => ({ ...x, field: x.field.slice(path.length + 1) }));
    };
    const add = (parent: string | null) => {
        const key = `i${++fresh}`;
        const next = unused()[0];
        if (choices && !next) return;
        const link: Link = next ? actionLink(next.name) : { label: '', target: { type: 'route', path: '/' }, enabled: true, hidden_on: [] };
        setItems(parent === null ? [...items(), { key, link, children: [] }] : items().map((i) => (i.key === parent ? { ...i, children: [...i.children, { key, link }] } : i)));
        setOpen(key);
        requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-item-key="${key}"] ${choices ? '[data-ui="item-action"] [data-ui="select-trigger"]' : '[data-ui="item-label"]'}`)?.focus());
    };
    const remove = (key: string) => {
        const taken = take(items(), key);
        if (!taken) return;
        // An item's sub-items go with it.
        setItems(taken.rest);
        announce(t('web.studio.pages.removed', { name: nameOf(taken.item.link) }));
        requestAnimationFrame(() => document.querySelector<HTMLElement>('[data-ui="item-add"]')?.focus());
    };
    const save = async () => {
        if (busy() || !changed()) return;
        setBusy(true);
        setError(null);
        const paths: Record<string, string> = {};
        items().forEach((i, n) => {
            paths[i.key] = `items[${n}]`;
            i.children.forEach((c, m) => (paths[c.key] = `items[${n}].children[${m}]`));
        });
        setSent(paths);
        // What is sent, taken once: an edit made while una-rs answers is not what it stored, and stays unsaved.
        const body = inputOf(items());
        const json = JSON.stringify(body);
        try {
            await send('PUT', `/admin/layout/menus/${encodeURIComponent(props.name)}`, body);
            setSaved(json);
            setExists(true);
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (e) {
            setError(e);
            if (e instanceof Problem) {
                const first = e.errors.map((x) => Object.entries(paths).filter(([, p]) => x.field.startsWith(`${p}.`)).sort((a, b) => b[1].length - a[1].length)[0]).find(Boolean);
                if (first) setOpen(first[0]);
                requestAnimationFrame(() => document.querySelector<HTMLElement>('[data-ui="menu-editor"] [aria-invalid="true"]')?.focus());
            }
        } finally {
            setBusy(false);
        }
    };
    const removeMenu = () => {
        if (deleteBusy()) return;
        setDeleteBusy(true);
        void send('DELETE', `/admin/layout/menus/${encodeURIComponent(props.name)}`)
            .then(() => {
                setSaved(JSON.stringify(inputOf(items())));
                setDeleting(false);
                notify({ title: t('web.studio.menus.deleted'), kind: 'success' });
                navigate('/studio/pages?tab=menus');
            })
            .catch((e) => {
                setDeleting(false);
                setError(e);
            })
            .finally(() => setDeleteBusy(false));
    };
    const row = (key: string, child: boolean, parentKey: string | null, nested: () => JSX.Element) => (
        <Show when={linkOf(key)}>
            {(link) => (
                <li
                    class={`menu-item${child ? ' child' : ''}`}
                    data-item
                    data-item-key={key}
                    data-ui="menu-item"
                    data-label={link().label}
                    data-moving={moving() === key ? 'true' : undefined}
                    onDragOver={(e) => {
                        if (dragged()?.startsWith('item-')) e.preventDefault();
                    }}
                    onDrop={(e) => {
                        const from = dragged();
                        if (!from?.startsWith('item-') || from === `item-${key}`) return;
                        e.preventDefault();
                        e.stopPropagation();
                        const src = from.slice(5);
                        const after = afterHalf(e, e.currentTarget);
                        // Among this item's neighbours: the top level, or its parent's sub-items.
                        const w = where(key);
                        if (!w) return;
                        const list = (w.parent === null ? items().map((i) => i.key) : items()[w.parent].children.map((c) => c.key)).filter((k) => k !== src);
                        put(src, parentKey, list.indexOf(key) + (after ? 1 : 0));
                    }}
                >
                    <ItemCard
                        id={key}
                        link={link()}
                        name={nameOf(link())}
                        child={child}
                        open={open() === key}
                        moving={moving() === key}
                        editable={editable()}
                        roles={roles}
                        errors={errorsOf(key)}
                        actions={choices && { all: choices, unused: unused() }}
                        onOpen={() => setOpen(open() === key ? null : key)}
                        onPick={(on) => setMoving(on ? key : null)}
                        onMove={(d) => step(key, d)}
                        onChange={(change) => setLink(key, change)}
                        onRemove={() => remove(key)}
                        onAddChild={child || choices ? undefined : () => add(key)}
                    />
                    {nested()}
                </li>
            )}
        </Show>
    );
    return (
        <div class="stack" data-ui="menu-editor" data-menu={props.name}>
            <p>
                <a href="/studio/pages?tab=menus" data-ui="menus-back">
                    {t('web.studio.menus.all')}
                </a>
            </p>
            <section class="card" aria-labelledby="menu-title">
                <h2 id="menu-title" class="card-title">
                    <code>{props.name}</code>
                </h2>
                <Show when={!exists()}>
                    <p class="notice" role="note">
                        {t('web.studio.menus.unsaved_new')}
                    </p>
                </Show>
                <Show when={choices} fallback={<p class="muted">{t('web.studio.menus.how')}</p>}>
                    <p class="muted" data-ui="menu-rows">
                        {has(`row_menu.${props.name}`) ? `${t(`row_menu.${props.name}`)} ` : ''}{t('web.studio.menus.actions_how')}
                    </p>
                </Show>
                <MoveHow />
                <Show when={fieldText(error(), 'items') ?? fieldText(error(), 'name')}>{(text) => <p class="form-error">{text()}</p>}</Show>
                <ol class="menu-items" data-ui="menu-items">
                    <For each={items().map((i) => i.key)}>
                        {(key) =>
                            row(key, false, null, () => (
                                <Show when={(items().find((i) => i.key === key)?.children.length ?? 0) > 0}>
                                    <ol class="menu-items children">
                                        <For each={items().find((i) => i.key === key)?.children.map((c) => c.key) ?? []}>{(ck) => row(ck, true, key, () => <></>)}</For>
                                    </ol>
                                </Show>
                            ))
                        }
                    </For>
                </ol>
                <Show when={items().length === 0}>
                    <p class="muted" data-ui="menu-empty">{choices ? t('web.studio.menus.actions_empty') : t('web.studio.menus.empty')}</p>
                </Show>
                <Show when={editable()}>
                    <button type="button" class="button" data-ui="item-add" aria-disabled={choices && !unused().length ? 'true' : undefined} onClick={() => add(null)}>
                        {choices ? t('web.studio.menus.add_action') : t('web.studio.menus.add')}
                    </button>
                    <Show when={choices && !unused().length}>
                        <span class="muted" data-ui="menu-all-actions">
                            {t('web.studio.menus.all_actions')}
                        </span>
                    </Show>
                </Show>
            </section>
            <Show when={editable()}>
                <div class="actions start sticky-actions card">
                    <button type="button" class="button primary" data-ui="menu-save" aria-disabled={busy() || !changed() ? 'true' : undefined} onClick={() => void save()}>
                        {t('web.save')}
                    </button>
                    <button
                        type="button"
                        class="button"
                        data-ui="menu-undo"
                        aria-disabled={JSON.stringify(inputOf(items())) === saved() ? 'true' : undefined}
                        onClick={() => {
                            setItems(itemsOf(JSON.parse(saved()) as MenuDef));
                            setOpen(null);
                            setError(null);
                        }}
                    >
                        {t('web.studio.settings.undo')}
                    </button>
                    <Show when={JSON.stringify(inputOf(items())) !== saved()}>
                        <span class="muted" role="status" data-ui="menu-unsaved">
                            {t('web.studio.settings.unsaved')}
                        </span>
                    </Show>
                    <ProblemNote error={error() instanceof Problem && (error() as Problem).errors.length > 0 ? null : error()} ui="menu-error" />
                    <Show when={exists() && may(me(), 'deleteMenu')}>
                        <button type="button" class="button grow-start" data-ui="menu-delete" onClick={() => setDeleting(true)}>
                            {t('web.studio.menus.delete')}
                        </button>
                    </Show>
                </div>
            </Show>
            <FormDialog open={deleting()} title={t('web.studio.menus.delete_named', { menu: props.name })} description={t('web.studio.menus.delete_sure')} submit={t('web.studio.roles.delete')} danger busy={deleteBusy()} error={null} onSubmit={removeMenu} onClose={() => setDeleting(false)} ui="menu-delete-form">
                <></>
            </FormDialog>
        </div>
    );
}

const targetSummary = (target: Target) => {
    switch (target.type) {
        case 'route':
            return target.path;
        case 'url':
            return target.href;
        case 'action':
            return t(`web.studio.menus.action.${target.action}`);
        case 'row_action':
            return target.action;
        default:
            return t(`web.studio.menus.target.${target.type}`);
    }
};

function ItemCard(props: {
    id: string;
    link: Link;
    name: string;
    child: boolean;
    open: boolean;
    moving: boolean;
    editable: boolean;
    roles: ReturnType<typeof useRoles>;
    errors: Schemas['FieldError'][];
    /** An action menu's item: the actions it may be, and those no other item is. */
    actions: { all: ActionInfo[]; unused: ActionInfo[] } | null;
    onOpen: () => void;
    onPick: (on: boolean) => void;
    onMove: (d: Direction) => void;
    onChange: (change: Partial<Link>) => void;
    onRemove: () => void;
    onAddChild?: () => void;
}): JSX.Element {
    const l = () => props.link;
    const err = (...fields: string[]) => {
        const e = props.errors.find((x) => fields.includes(x.field));
        return e ? (has(`problem.${e.code}`) ? t(`problem.${e.code}`) : t('web.problem.field', { code: e.code })) : null;
    };
    const setTarget = (type: (typeof TARGETS)[number]) => {
        const target: Target =
            type === 'route' ? { type, path: '/' } : type === 'url' ? { type, href: 'https://' } : type === 'action' ? { type, action: 'sign_in' } : ({ type } as Target);
        props.onChange({ target });
    };
    const panel = `item-panel-${props.id}`;
    // Getters, so a problem coming or going changes the select's attributes without making it again.
    const actionAria = {
        'aria-describedby': `${panel}-help ${panel}-error`,
        get 'aria-invalid'() {
            return err('target') ? 'true' : undefined;
        },
    };
    const action = () => actionOf(l());
    const info = () => props.actions?.all.find((a) => a.name === action());
    const chips = createMemo(() =>
        [
            l().enabled === false ? t('web.studio.pages.off') : '',
            l().emphasis && l().emphasis !== 'default' ? t(`web.studio.menus.emphasis.${l().emphasis}`) : '',
            info() && !info()!.enabled ? t('web.studio.menus.module_off', { module: info()!.module }) : '',
            l().visible_to?.length ? t('web.studio.pages.for_roles', { roles: l().visible_to!.join(', ') }) : '',
            l().platforms?.length ? l().platforms!.map((p) => t(`web.studio.pages.platform.${p}`)).join(', ') : '',
            l().hidden_on?.length ? t('web.studio.pages.hidden_on', { screens: l().hidden_on!.map((s) => t(`web.studio.pages.screen.${s}`)).join(', ') }) : '',
        ].filter(Boolean),
    );
    return (
        <div class="item-card" data-invalid={props.errors.length ? 'true' : undefined}>
            <div class="block-head">
                <Show when={props.editable}>
                    <MoveHandle
                        id={`item-${props.id}`}
                        label={t('web.studio.move.named', { name: props.name })}
                        moving={props.moving}
                        onPick={props.onPick}
                        onMove={props.onMove}
                        prev={props.child ? t('web.studio.menus.out') : null}
                        next={props.child || props.actions ? null : t('web.studio.menus.in')}
                    />
                </Show>
                <button type="button" class="button link block-name" aria-expanded={props.open ? 'true' : 'false'} aria-controls={panel} data-ui="item-open" onClick={() => props.onOpen()}>
                    <strong>{props.name}</strong>
                    <span class="muted">{targetSummary(l().target)}</span>
                </button>
                <Show when={chips().length > 0}>
                    <span class="chips">
                        <For each={chips()}>{(s) => <span class="chip">{s}</span>}</For>
                    </span>
                </Show>
                <Show when={props.errors.length > 0}>
                    <span class="chip warn">{t('web.studio.pages.has_errors')}</span>
                </Show>
            </div>
            <Show when={props.open && props.actions}>
                {(a) => (
                    <div class="block-panel stack" id={panel} data-ui="item-panel">
                        <label class="ui-field inline">
                            <input type="checkbox" role="switch" class="ui-switch" checked={l().enabled !== false} disabled={!props.editable} onChange={(e) => props.onChange({ enabled: e.currentTarget.checked })} />
                            <span class="ui-label">{t('web.studio.pages.shown')}</span>
                        </label>
                        <div class="ui-field" data-ui="item-action">
                            <label class="ui-label" for={`${panel}-action`}>
                                {t('web.studio.menus.action')}
                            </label>
                            <ChoiceSelect
                                id={`${panel}-action`}
                                required
                                disabled={!props.editable}
                                choices={a()
                                    .all.filter((x) => x.name === action() || a().unused.includes(x))
                                    .map((x) => ({ value: x.name, label: has(`row_action.${x.name}`) ? t(`row_action.${x.name}`) : x.name }))}
                                value={action() ?? ''}
                                onChange={(v) => v && v !== action() && props.onChange(actionLink(v, l()))}
                                aria={actionAria}
                            />
                            <Show when={info() && has(`row_action.${info()!.name}.help`)}>
                                <span class="ui-help" id={`${panel}-help`} data-ui="item-action-help">
                                    {t(`row_action.${info()!.name}.help`)}
                                </span>
                            </Show>
                            <Show when={err('target')}>
                                {(e) => (
                                    <span class="field-error" id={`${panel}-error`} data-ui="field-error">
                                        {e()}
                                    </span>
                                )}
                            </Show>
                        </div>
                        <RolePicker label={t('web.studio.pages.who_sees')} roles={props.roles} value={l().visible_to ?? null} onChange={(visible_to) => props.onChange({ visible_to })} error={err('visible_to')} ui="item-roles" />
                        <Show when={props.editable}>
                            <div class="actions start">
                                <button type="button" class="button small" data-ui="item-remove" onClick={() => props.onRemove()}>
                                    {t('web.studio.pages.remove')}
                                </button>
                            </div>
                        </Show>
                    </div>
                )}
            </Show>
            <Show when={props.open && !props.actions}>
                <div class="block-panel stack" id={panel} data-ui="item-panel">
                    <label class="ui-field inline">
                        <input type="checkbox" role="switch" class="ui-switch" checked={l().enabled !== false} disabled={!props.editable} onChange={(e) => props.onChange({ enabled: e.currentTarget.checked })} />
                        <span class="ui-label">{t('web.studio.pages.shown')}</span>
                    </label>
                    <div class="field-row">
                        <PlainField label={t('web.studio.menus.label')} value={l().label} readonly={!props.editable} error={err('label')} onInput={(label) => props.onChange({ label })} ui="item-label" />
                        <PlainField label={t('web.studio.menus.label_key')} help={t('web.studio.pages.key_help')} value={l().label_key ?? ''} readonly={!props.editable} error={err('label_key')} onInput={(k) => props.onChange({ label_key: k.trim() || null })} />
                        <PlainField label={t('web.studio.pages.icon')} help={t('web.studio.pages.icon_help')} value={l().icon ?? ''} readonly={!props.editable} error={err('icon')} onInput={(i) => props.onChange({ icon: i.trim() || null })} />
                        <ChoiceControl
                            id={`${panel}-emphasis`}
                            ui="item-emphasis"
                            label={t('web.studio.menus.emphasis')}
                            required
                            disabled={!props.editable}
                            choices={EMPHASES.map((e) => ({ value: e, label: t(`web.studio.menus.emphasis.${e}`) }))}
                            value={l().emphasis ?? 'default'}
                            onChange={(v) => props.onChange({ emphasis: v as Emphasis })}
                        />
                    </div>
                    <div class="field-row">
                        <ChoiceControl
                            id={`${panel}-target`}
                            ui="item-target"
                            label={t('web.studio.menus.leads_to')}
                            required
                            disabled={!props.editable}
                            choices={TARGETS.map((type) => ({ value: type, label: t(`web.studio.menus.target.${type}`) }))}
                            value={l().target.type}
                            onChange={(type) => type !== l().target.type && setTarget(type as (typeof TARGETS)[number])}
                        />
                        <Show when={l().target.type === 'route'}>
                            <PlainField label={t('web.studio.pages.path')} value={(l().target as { path: string }).path ?? ''} readonly={!props.editable} error={err('target', 'target.path')} onInput={(path) => props.onChange({ target: { type: 'route', path } })} ui="item-path" />
                        </Show>
                        <Show when={l().target.type === 'url'}>
                            <PlainField label={t('web.studio.menus.address')} type="url" value={(l().target as { href: string }).href ?? ''} readonly={!props.editable} error={err('target', 'target.href')} onInput={(href) => props.onChange({ target: { type: 'url', href } })} ui="item-href" />
                        </Show>
                        <Show when={l().target.type === 'action'}>
                            <ChoiceControl
                                id={`${panel}-target-action`}
                                ui="item-target-action"
                                label={t('web.studio.menus.action')}
                                required
                                disabled={!props.editable}
                                choices={ACTIONS.map((a) => ({ value: a, label: t(`web.studio.menus.action.${a}`) }))}
                                value={(l().target as { action?: string }).action ?? ''}
                                onChange={(a) => props.onChange({ target: { type: 'action', action: a as Action } })}
                            />
                        </Show>
                    </div>
                    <RolePicker label={t('web.studio.pages.who_sees')} roles={props.roles} value={l().visible_to ?? null} onChange={(visible_to) => props.onChange({ visible_to })} error={err('visible_to')} ui="item-roles" />
                    <div class="field-row">
                        <PlatformPicker value={l().platforms} onChange={(platforms) => props.onChange({ platforms })} />
                        <ScreenPicker label={t('web.studio.pages.hidden_on_screens')} value={l().hidden_on ?? []} onChange={(hidden_on) => props.onChange({ hidden_on })} />
                    </div>
                    <Show when={props.editable}>
                        <div class="actions start">
                            <Show when={props.onAddChild}>
                                <button type="button" class="button small" data-ui="item-add-child" onClick={() => props.onAddChild?.()}>
                                    {t('web.studio.menus.add_child')}
                                </button>
                            </Show>
                            <button type="button" class="button small" data-ui="item-remove" onClick={() => props.onRemove()}>
                                {t('web.studio.pages.remove')}
                            </button>
                        </div>
                    </Show>
                </div>
            </Show>
        </div>
    );
}
