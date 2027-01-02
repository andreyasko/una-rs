/**
 * Studio > Categories: the parts of Discussions and the categories of
 * posts, a tab each, for whoever may change them: Studio's content part, or
 * the kind's own permission, which shows its tab alone. Discussions' are a
 * tree (`listAdminDiscussionCategories`, `createDiscussionCategory`,
 * `updateDiscussionCategory`, `deleteDiscussionCategory`) and may be limited
 * to some roles; posts' are a list (`listAdminPostCategories` and its
 * three). A category moves among its siblings here, and under another
 * parent in its dialog, where who sees it is said: moving it out of a
 * limited one shows its discussions to more people.
 */
import { createSignal, createUniqueId, flush, For, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { send } from '../app/send';
import { me } from '../app/session';
import { Icon } from '../frame/icon';
import { ChoiceControl } from '../ui/form-controls';
import { RadioCards } from '../ui/radio';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { CATEGORY_ICONS, hasChildren, lastPosition, merged, moved, parents, rows, siblingsOf, slugFrom, slugOk, type Category, type Row } from './content-categories';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { load, ProblemNote, Waiting, type Loaded } from './load';
import { ManageActions } from './manage';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus, type Direction } from './reorder';

type Kind = 'discussions' | 'posts';
type AudienceRole = Schemas['AudienceRole'];

const LIST = { discussions: 'listAdminDiscussionCategories', posts: 'listAdminPostCategories' } as const;
const KINDS: readonly Kind[] = ['discussions', 'posts'];

const pathOf = (kind: Kind, id?: string) => `/admin/${kind}/categories${id === undefined ? '' : `/${encodeURIComponent(id)}`}`;

/** The whole category, as a change of its kind takes it. */
function bodyOf(kind: Kind, c: Category) {
    const own = { slug: c.slug, name: c.name, position: c.position };
    if (kind === 'posts') return own;
    return { ...own, description: c.description ?? '', icon: c.icon ?? null, parent_id: c.parent_id ?? null, visible_to: c.visible_to ?? null };
}

const isCode = (e: unknown, code: string) => e instanceof Problem && e.code === code;

export function ContentCategories(): JSX.Element {
    const tabs = KINDS.filter((kind) => may(me(), LIST[kind])).map((kind) => ({
        value: kind,
        label: t(`web.studio.content_categories.tab.${kind}`),
        panel: () => <CategoryList kind={kind} />,
    }));
    return (
        <div class="card" data-ui="studio-categories">
            <Tabs label={t('web.studio.area.categories')} tabs={tabs} />
        </div>
    );
}

function CategoryList(props: { kind: Kind }): JSX.Element {
    // Each tab is one kind for as long as it is drawn.
    const kind = untrack(() => props.kind);
    const tree = kind === 'discussions';
    const list = load(() => get<Category[]>(pathOf(kind)));
    const roles = tree ? load(() => get<AudienceRole[]>('/content/audience-roles')) : null;
    const [moving, setMoving] = createSignal<string | null>(null);
    const [editing, setEditing] = createSignal<Category | 'new' | null>(null);
    const [deleting, setDeleting] = createSignal<Category | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);

    const all = () => list.data() ?? [];
    const roleName = (key: string) => roles?.data()?.find((r) => r.key === key)?.title ?? key;

    const move = async (id: string, to: (order: Category[]) => number) => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            // From the list as it is now: a change replaces the whole category, and someone may have limited one since.
            const now = await get<Category[]>(pathOf(kind));
            const writes = moved(now, id, to(siblingsOf(now, id)));
            for (const w of writes) {
                await send('PUT', pathOf(kind, w.id), bodyOf(kind, { ...now.find((c) => c.id === w.id)!, position: w.position }));
            }
        } catch (e) {
            setError(e);
            const words = problemText(e);
            if (words) notify({ title: words, kind: 'error' });
        }
        // Whatever was written is shown, also when a write failed.
        await list.reload();
        setBusy(false);
        flush();
        refocus(`${kind}:${id}`);
        if (error()) return;
        const order = siblingsOf(all(), id);
        const it = order.find((c) => c.id === id);
        if (!it) return;
        const parent = all().find((c) => c.id === it.parent_id);
        announce(t('web.studio.move.moved', { position: order.indexOf(it) + 1, count: order.length, place: parent?.name ?? t(`web.studio.content_categories.tab.${kind}`) }));
    };

    const step = (row: Row, d: Direction) => {
        const to = d === 'up' ? row.at - 1 : d === 'down' ? row.at + 1 : -1;
        if (to < 0 || to >= row.count) return announce(t('web.studio.move.edge'));
        void move(row.category.id, () => to);
    };

    /** The category dragged, when it may land beside `id`: one with the same parent. */
    const landing = (id: string) => {
        const key = dragged();
        const from = key?.startsWith(`${kind}:`) ? key.slice(kind.length + 1) : null;
        return from && from !== id && siblingsOf(all(), id).some((c) => c.id === from) ? from : null;
    };
    const drop = (id: string, after: boolean) => {
        const from = landing(id);
        if (!from) return;
        void move(from, (order) => {
            const rest = order.filter((c) => c.id !== from);
            return rest.findIndex((c) => c.id === id) + (after ? 1 : 0);
        });
    };

    const askDelete = (c: Category) => {
        if (hasChildren(all(), c.id)) return notify({ title: t('problem.has_subcategories'), kind: 'error' });
        setDeleting(c);
    };

    const line = (row: Row) => {
        const c = row.category;
        return (
            <tr
                data-ui="category-row"
                data-item={c.id}
                data-slug={c.slug}
                data-depth={row.depth}
                onDragOver={(e) => landing(c.id) && e.preventDefault()}
                onDrop={(e) => {
                    e.preventDefault();
                    drop(c.id, afterHalf(e, e.currentTarget));
                }}
            >
                <td class="nowrap category-order" data-alone={row.count > 1 ? undefined : ''} data-label={t('web.studio.content_categories.order')}>
                    <Show when={row.count > 1}>
                        <MoveHandle
                            id={`${kind}:${c.id}`}
                            label={t('web.studio.move.named', { name: c.name })}
                            moving={moving() === c.id}
                            onPick={(on) => setMoving(on ? c.id : null)}
                            onMove={(d) => step(row, d)}
                        />
                    </Show>
                </td>
                <td class="manage-primary-cell">
                    <div class="manage-cell-main category-cell">
                        <Show when={tree}>
                            <span class="manage-thumb app-badge" data-cat="content" aria-hidden="true">
                                <Icon name={c.icon} or="folder" />
                            </span>
                        </Show>
                        <div class="manage-copy">
                            <div class="manage-title" data-ui="category-name">
                                {c.name}
                            </div>
                            <div class="manage-sub">
                                <code>{c.slug}</code>
                                <Show when={c.description}> · {c.description}</Show>
                            </div>
                        </div>
                    </div>
                </td>
                <Show when={tree}>
                    <td data-label={t('web.studio.content_categories.seen_by')} data-ui="category-seen">
                        <Show when={row.seen} fallback={t('web.studio.content_categories.everyone')}>
                            {(seen) => (
                                <Show when={seen().length > 0} fallback={<span class="u-pill warn">{t('web.studio.content_categories.nobody')}</span>}>
                                    <ul class="chips">
                                        <For each={seen()}>{(r) => <li class="u-pill">{roleName(r)}</li>}</For>
                                    </ul>
                                </Show>
                            )}
                        </Show>
                    </td>
                </Show>
                <td class="end manage-actions-cell">
                    <ManageActions
                        subject={c.name}
                        actions={[
                            { id: 'edit', label: t('web.studio.content_categories.edit_named', { name: c.name }), icon: 'edit', ui: 'category-edit', popup: 'dialog', onClick: () => setEditing(c) },
                            { id: 'delete', label: t('web.studio.content_categories.delete_named', { name: c.name }), icon: 'delete', danger: true, ui: 'category-delete', popup: 'dialog', onClick: () => askDelete(c) },
                        ]}
                    />
                </td>
            </tr>
        );
    };

    const off = () => list.data() === undefined && isCode(list.error(), 'not_found');

    return (
        <Show
            when={!off()}
            fallback={
                <p class="muted" data-ui="categories-off">
                    {t(`web.studio.content_categories.off.${kind}`)}
                </p>
            }
        >
            <Waiting loaded={list}>
                <div class="stack" data-ui="categories" data-kind={kind}>
                    <div class="toolbar">
                        <p class="muted grow">{t(`web.studio.content_categories.about.${kind}`)}</p>
                        <button type="button" class="button primary small" data-ui="category-new" onClick={() => setEditing('new')}>
                            {t('web.studio.content_categories.new')}
                        </button>
                    </div>
                    <ProblemNote error={error()} ui="category-move-error" />
                    <MoveHow />
                    <Show when={all().length > 0} fallback={<p class="muted" data-ui="categories-empty">{t(`web.studio.content_categories.empty.${kind}`)}</p>}>
                        <div class="manage-wrap">
                            <div class="table-scroll">
                                <table class="table manage-table" data-ui="categories-table" aria-busy={busy() ? 'true' : undefined}>
                                    <thead>
                                        <tr>
                                            <th scope="col">{t('web.studio.content_categories.order')}</th>
                                            <th scope="col">{t('web.studio.content_categories.category')}</th>
                                            <Show when={tree}>
                                                <th scope="col">{t('web.studio.content_categories.seen_by')}</th>
                                            </Show>
                                            <th scope="col" class="end">{t('web.studio.content_categories.actions')}</th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        <For each={rows(all())}>{line}</For>
                                    </tbody>
                                </table>
                            </div>
                        </div>
                    </Show>
                    <CategoryForm kind={kind} target={editing()} all={all()} roles={roles} roleName={roleName} onSaved={list.reload} onClose={() => setEditing(null)} />
                    <DeleteForm kind={kind} target={deleting()} all={all()} onDeleted={list.reload} onClose={() => setDeleting(null)} />
                </div>
            </Waiting>
        </Show>
    );
}

/** A choice's label with its place in the tree, which a list of names alone would lose. */
const placed = (all: Category[], row: Row): string => {
    const names = [row.category.name];
    for (let up = all.find((c) => c.id === row.category.parent_id); up && names.length < 8; up = all.find((c) => c.id === up!.parent_id)) names.unshift(up.name);
    return names.join(' › ');
};

function CategoryForm(props: {
    kind: Kind;
    target: Category | 'new' | null;
    all: Category[];
    roles: Loaded<AudienceRole[]> | null;
    roleName: (key: string) => string;
    onSaved: () => Promise<void>;
    onClose: () => void;
}): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [local, setLocal] = createSignal<Record<string, string>>({});
    const current = () => (props.target && props.target !== 'new' ? props.target : null);

    const done = () => {
        setBusy(false);
        setError(null);
        setLocal({});
        props.onClose();
    };

    const fieldError = (field: string): string | null => {
        if (local()[field]) return local()[field]!;
        if (field === 'slug' && isCode(error(), 'slug_taken')) return problemText(error());
        return fieldText(error(), field);
    };

    const submit = async (form: FormData, picked: { icon: string; limited: boolean }) => {
        const opened = current();
        const text = (name: string) => String(form.get(name) ?? '').trim();
        const name = text('name');
        const slug = text('slug') || (opened ? '' : slugFrom(name));
        const wrong: Record<string, string> = {};
        if (!name) wrong.name = t('web.studio.content_categories.name_required');
        else if (!slugOk(slug)) wrong.slug = t(text('slug') || opened ? 'problem.invalid_slug' : 'web.studio.content_categories.slug_needed');
        const edited: Partial<Category> = { name, slug };
        if (props.kind === 'discussions') {
            edited.description = text('description');
            edited.parent_id = text('parent_id') || null;
            edited.icon = picked.icon || null;
            edited.visible_to = picked.limited ? form.getAll('visible_to').map(String) : null;
            // Shown to nobody only where it already was: nothing ticked is more likely forgotten than meant.
            if (picked.limited && !edited.visible_to!.length && opened?.visible_to?.length !== 0) wrong.visible_to = t('web.studio.content_categories.roles_required');
        }
        setLocal(wrong);
        setError(null);
        if (Object.keys(wrong).length) return focusInvalid('category-form');
        setBusy(true);
        try {
            // As it is now, whatever changed while the dialog was open.
            const now = await get<Category[]>(pathOf(props.kind));
            if (opened) {
                const body = merged(opened, now.find((c) => c.id === opened.id) ?? opened, edited);
                // Under another parent it goes last, as a new one does.
                if ((body.parent_id ?? null) !== (opened.parent_id ?? null)) body.position = lastPosition(now, body.parent_id ?? null);
                await send('PUT', pathOf(props.kind, opened.id), bodyOf(props.kind, body));
            } else {
                await send('POST', pathOf(props.kind), bodyOf(props.kind, { id: '', name, slug, ...edited, position: lastPosition(now, edited.parent_id ?? null) }));
            }
            await props.onSaved();
            done();
            notify({ title: t(opened ? 'web.studio.content_categories.saved' : 'web.studio.content_categories.created', { name }), kind: 'success' });
        } catch (e) {
            setBusy(false);
            setError(e);
            focusInvalid('category-form');
        }
    };

    let picked = { icon: '', limited: false };
    return (
        <FormDialog
            open={props.target !== null}
            title={current() ? t('web.studio.content_categories.edit_named', { name: current()!.name }) : t('web.studio.content_categories.new')}
            submit={t(current() ? 'web.save' : 'web.studio.content_categories.create')}
            busy={busy()}
            error={fieldError('slug') && isCode(error(), 'slug_taken') ? null : error()}
            noValidate
            ui="category-form"
            onSubmit={(form) => void submit(form, picked)}
            onClose={() => !busy() && done()}
        >
            <Show when={props.target} keyed>
                {(target) => (
                    <>
                        <TextField name="name" label={t('web.studio.content_categories.name')} value={target === 'new' ? '' : target.name} required maxlength={80} error={fieldError('name')} />
                        <TextField
                            name="slug"
                            label={t('web.studio.content_categories.slug')}
                            help={t(target === 'new' ? 'web.studio.content_categories.slug_help_new' : 'web.studio.content_categories.slug_help')}
                            value={target === 'new' ? '' : target.slug}
                            maxlength={48}
                            error={fieldError('slug')}
                        />
                        <Show when={props.kind === 'discussions'}>
                            <TreeFields target={target} all={props.all} roles={props.roles} roleName={props.roleName} fieldError={fieldError} onPicked={(p) => (picked = p)} />
                        </Show>
                    </>
                )}
            </Show>
        </FormDialog>
    );
}

/** What only a discussion category has: its words, its place, who sees it and its icon. */
function TreeFields(props: {
    target: Category | 'new';
    all: Category[];
    roles: Loaded<AudienceRole[]> | null;
    roleName: (key: string) => string;
    fieldError: (field: string) => string | null;
    onPicked: (picked: { icon: string; limited: boolean }) => void;
}): JSX.Element {
    const id = createUniqueId();
    const start = untrack(() => {
        const c = props.target === 'new' ? null : props.target;
        return {
            id: c?.id ?? null,
            description: c?.description ?? '',
            icon: c?.icon ?? '',
            limited: c?.visible_to != null,
            roles: c?.visible_to ?? [],
            parent: c?.parent_id ?? '',
            places: parents(props.all, c?.id ?? null).map((row) => ({ value: row.category.id, label: placed(props.all, row) })),
        };
    });
    const [icon, setIcon] = createSignal(start.icon);
    const [limited, setLimited] = createSignal(start.limited);
    const [parent, setParent] = createSignal(start.parent);
    const pick = () => props.onPicked({ icon: icon(), limited: limited() });
    untrack(pick);

    /** The site's roles, and those the category has already whether or not the site still offers them. */
    const roleKeys = () => {
        const offered = (props.roles?.data() ?? []).map((r) => r.key);
        return [...offered, ...start.roles.filter((r) => !offered.includes(r))];
    };
    /** Who the chosen parent lets in, when it is limited. */
    const outer = () => rows(props.all).find((r) => r.category.id === parent())?.seen ?? null;
    /** An icon this app doesn't draw stays as it is until another is chosen. */
    const icons = () => ['', ...(start.icon && !CATEGORY_ICONS.includes(start.icon) ? [start.icon] : []), ...CATEGORY_ICONS];
    const iconName = (name: string) =>
        !name ? t('web.studio.content_categories.icon.none') : CATEGORY_ICONS.includes(name) ? t(`web.studio.content_categories.icon.${name}`) : name;

    return (
        <>
            <div class="ui-field" data-field="description">
                <label class="ui-label" for={`${id}-description`}>
                    {t('web.studio.content_categories.description')}
                </label>
                <textarea
                    id={`${id}-description`}
                    class="ui-input"
                    name="description"
                    rows={2}
                    maxlength={500}
                    ref={(el: HTMLTextAreaElement) => (el.value = start.description)}
                    aria-invalid={props.fieldError('description') ? 'true' : undefined}
                    aria-describedby={props.fieldError('description') ? `${id}-description-error` : undefined}
                />
                <Show when={props.fieldError('description')}>
                    <span class="field-error" id={`${id}-description-error`} data-ui="field-error">
                        {props.fieldError('description')}
                    </span>
                </Show>
            </div>
            <ChoiceControl
                id={`${id}-parent`}
                name="parent_id"
                ui="category-parent"
                label={t('web.studio.content_categories.parent')}
                none={t('web.studio.content_categories.parent_none')}
                choices={start.places}
                value={parent()}
                onChange={setParent}
                error={props.fieldError('parent_id')}
            />
            <fieldset class="setting-group" data-ui="category-roles">
                <legend>{t('web.studio.content_categories.seen_by')}</legend>
                <label class="check">
                    <input
                        type="checkbox"
                        data-ui="category-limited"
                        ref={(el: HTMLInputElement) => (el.checked = start.limited)}
                        onChange={(e) => {
                            setLimited(e.currentTarget.checked);
                            props.onPicked({ icon: icon(), limited: e.currentTarget.checked });
                        }}
                    />
                    {t('web.studio.content_categories.limited')}
                </label>
                <Show when={limited()}>
                    <div class="checks">
                        <For each={roleKeys()}>
                            {(key) => (
                                <label class="check">
                                    <input
                                        type="checkbox"
                                        name="visible_to"
                                        value={key}
                                        data-role={key}
                                        ref={(el: HTMLInputElement) => (el.checked = start.roles.includes(key))}
                                        aria-invalid={props.fieldError('visible_to') ? 'true' : undefined}
                                        aria-describedby={props.fieldError('visible_to') ? `${id}-roles-error` : undefined}
                                    />
                                    {props.roleName(key)}
                                </label>
                            )}
                        </For>
                    </div>
                    <ProblemNote error={props.roles?.error()} ui="category-roles-error" />
                </Show>
                <Show when={outer()}>
                    {(seen) => (
                        <p class="ui-help" data-ui="category-outer">
                            {seen().length > 0
                                ? t('web.studio.content_categories.inside_limited', { roles: seen().map(props.roleName).join(', ') })
                                : t('web.studio.content_categories.inside_nobody')}
                        </p>
                    )}
                </Show>
                <Show when={props.fieldError('visible_to')}>
                    <span class="field-error" id={`${id}-roles-error`} data-ui="field-error">
                        {props.fieldError('visible_to')}
                    </span>
                </Show>
            </fieldset>
            <div class="ui-field" data-field="icon">
                <span class="ui-label" aria-hidden="true">
                    {t('web.studio.content_categories.icon')}
                </span>
                <RadioCards<string>
                    label={t('web.studio.content_categories.icon')}
                    ui="category-icon"
                    icons
                    value={icon()}
                    options={icons().map((name) => ({ value: name, label: iconName(name), visual: () => (name ? <Icon name={name} or="folder" /> : <span aria-hidden="true">–</span>) }))}
                    onValueChange={(name) => {
                        setIcon(name);
                        props.onPicked({ icon: name, limited: limited() });
                    }}
                />
                <Show when={props.fieldError('icon')}>
                    <span class="field-error" data-ui="field-error">
                        {props.fieldError('icon')}
                    </span>
                </Show>
            </div>
        </>
    );
}

function DeleteForm(props: { kind: Kind; target: Category | null; all: Category[]; onDeleted: () => Promise<void>; onClose: () => void }): JSX.Element {
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const occupied = () => isCode(error(), 'category_not_empty');

    const done = () => {
        setBusy(false);
        setError(null);
        props.onClose();
    };

    const run = async (form: FormData) => {
        const target = props.target;
        if (!target) return;
        const to = String(form.get('move_to') ?? '');
        setBusy(true);
        setError(null);
        try {
            await send('DELETE', `${pathOf(props.kind, target.id)}${to ? `?move_to=${encodeURIComponent(to)}` : ''}`);
            await props.onDeleted();
            done();
            notify({ title: t('web.studio.content_categories.deleted', { name: target.name }), kind: 'success' });
        } catch (e) {
            setBusy(false);
            setError(e);
            focusInvalid('category-delete-form');
        }
    };

    return (
        <FormDialog
            open={props.target !== null}
            title={t('web.studio.content_categories.delete_title', { name: props.target?.name ?? '' })}
            description={t(`web.studio.content_categories.delete_text.${props.kind}`)}
            submit={t('web.studio.content_categories.delete')}
            busy={busy()}
            error={occupied() ? null : error()}
            danger
            ui="category-delete-form"
            onSubmit={(form) => void run(form)}
            onClose={() => !busy() && done()}
        >
            <Show when={props.kind === 'discussions' && props.target} keyed>
                {(target) => (
                    <ChoiceControl
                        id="category-move-to"
                        name="move_to"
                        ui="category-move-to"
                        label={t('web.studio.content_categories.move_to')}
                        help={t('web.studio.content_categories.move_to_help')}
                        none={t('web.studio.content_categories.move_to_none')}
                        choices={rows(props.all)
                            .filter((r) => r.category.id !== target.id)
                            .map((r) => ({ value: r.category.id, label: placed(props.all, r) }))}
                        error={occupied() ? problemText(error()) : fieldText(error(), 'move_to')}
                    />
                )}
            </Show>
        </FormDialog>
    );
}
