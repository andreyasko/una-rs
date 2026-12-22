/**
 * Studio > Pages and menus (`studio.structure`).
 *
 * - The pages (`listPages`): a table of every page by its path, a filter,
 *   and a new page (`createPage`). A page opens its builder at
 *   `/studio/pages/<id>` (`getPageDefinition`, `updatePage`,
 *   `deletePage`): its path, title, who may open it and its layout, as a
 *   picture of its cells; its blocks in each cell, moved by the three ways
 *   of reorder.tsx (within a cell and to the cell beside), added from the
 *   site's block types (`listBlockTypes`), each with its words, icons, who
 *   sees it, platforms, the screens it is hidden on, its frame, and its
 *   parameters as a form made from the type's schema (schema-form.tsx).
 *   Saved whole, as `updatePage` takes it; una-rs's errors show at the
 *   block and the field they name (`blocks[2].params.limit`). Before
 *   saving, *Preview* asks una-rs how the page resolves now
 *   (`previewPage`: as yourself or a guest, on the web or in the app, at a
 *   path that fills its `{name}` segments), and *Open the page* opens what
 *   is saved, in a tab of its own.
 * - The menus (menus.tsx).
 *
 * Unsaved changes are guarded when leaving (unsaved.ts).
 */
import { createMemo, createSignal, For, Match, Show, Switch } from 'solid-js';
import { useLocation, useNavigate } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { send } from '../app/send';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText } from '../app/problems';
import { me } from '../app/session';
import { ChoiceControl } from '../ui/form-controls';
import { Tabs } from '../ui/tabs';
import { may } from './access';
import { keysAsSent } from './block-keys';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { humanize, load, ProblemNote, Waiting } from './load';
import { ManageThumb } from './manage';
import { MenuEditor, MenuList } from './menus';
import { LayoutSelector } from './layout-selector';
import { emptyHeaderDesign, HeaderSettingsFields, SectionEditor, SectionList } from './sections';
import { PlainField, PLATFORMS, PlatformPicker, RolePicker, ScreenPicker, useRoles, worded } from './pickers';
import { afterHalf, announce, dragged, MoveHandle, MoveHow, refocus, type Direction } from './reorder';
import { SchemaForm, type Json, type JsonSchema } from './schema-form';
import { useUnsaved } from './unsaved';
import './pages.css';

type Summary = Schemas['PageSummary'];
type Definition = Schemas['PageDefinition'];
type BlockInput = Schemas['BlockInput'];
type BlockType = Schemas['BlockType'];
type Layout = Schemas['Layout'];
type Screen = Schemas['Screen'];
type Platform = Schemas['Platform'];
type Role = Schemas['RoleInfo'];
type Resolved = Schemas['ResolvedPage'];
type SectionDef = Schemas['SectionDefinition'];
type MenuDef = Schemas['MenuDefinition'];

export const LAYOUTS: Record<Layout, string[]> = {
    single: ['main'],
    sidebar_right: ['main', 'side'],
    sidebar_left: ['side', 'main'],
    three_columns: ['left', 'main', 'right'],
};
const cellWords = (cell: string) => t(`web.studio.pages.cell.${cell}`);

export function Pages(props: { parts: string[] }): JSX.Element {
    // Read as the path changes: the area stays mounted from the list to a page and back.
    const first = () => props.parts[1];
    const second = () => props.parts[2];
    return (
        <Switch fallback={<PageAndMenuLists />}>
            <Match when={first() === 'menu' && second()}>{(name) => <For each={[name()]}>{(n) => <MenuEditor name={n} />}</For>}</Match>
            <Match when={first() === 'section' && second()}>{(name) => <For each={[name()]}>{(n) => <SectionEditor name={n} />}</For>}</Match>
            <Match when={first() && first() !== 'menu' && first() !== 'section' && first()}>{(id) => <For each={[id()]}>{(i) => <PageEditor id={i} />}</For>}</Match>
        </Switch>
    );
}

function PageAndMenuLists(): JSX.Element {
    const location = useLocation();
    const navigate = useNavigate();
    const tab = () => {
        const q = new URLSearchParams(location.search).get('tab');
        return q === 'menus' || q === 'sections' ? q : 'pages';
    };
    return (
        <div class="card">
            <Tabs
                label={t('web.studio.area.pages')}
                value={tab()}
                onChange={(v) => navigate(v === 'pages' ? '/studio/pages' : `/studio/pages?tab=${v}`, { replace: true })}
                tabs={[
                    { value: 'pages', label: t('web.studio.pages.pages'), panel: () => <PageList /> },
                    { value: 'sections', label: t('web.studio.pages.sections'), panel: () => <SectionList /> },
                    { value: 'menus', label: t('web.studio.pages.menus'), panel: () => <MenuList /> },
                ]}
            />
        </div>
    );
}

function PageList(): JSX.Element {
    const pages = load(() => get<Summary[]>('/admin/layout/pages'));
    const navigate = useNavigate();
    const [filter, setFilter] = createSignal('');
    const [adding, setAdding] = createSignal(false);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const shown = createMemo(() => {
        const q = filter().trim().toLowerCase();
        return [...(pages.data() ?? [])].sort((a, b) => a.uri.localeCompare(b.uri)).filter((p) => !q || p.uri.includes(q) || worded(p.title, p.title_key).toLowerCase().includes(q));
    });
    const create = (form: FormData) => {
        setError(null);
        setBusy(true);
        void send<Definition>('POST', '/admin/layout/pages', { uri: String(form.get('uri') ?? '').trim(), title: String(form.get('title') ?? '').trim(), layout: String(form.get('layout')), blocks: [] })
            .then((page) => {
                setAdding(false);
                notify({ title: t('web.saved'), kind: 'success' });
                navigate(`/studio/pages/${page.id}`);
            })
            .catch((e) => {
                setError(e);
                focusInvalid('page-new-form');
            })
            .finally(() => setBusy(false));
    };
    return (
        <Waiting loaded={pages}>
            <div class="stack" data-ui="page-list">
                <div class="toolbar">
                    <label class="ui-field grow">
                        <span class="ui-label">{t('web.studio.pages.filter')}</span>
                        <input class="ui-input small" type="search" value={filter()} onInput={(e) => setFilter(e.currentTarget.value)} data-ui="pages-filter" />
                    </label>
                    <Show when={may(me(), 'createPage')}>
                        <button type="button" class="button primary small" data-ui="page-new" onClick={() => setAdding(true)}>
                            {t('web.studio.pages.new')}
                        </button>
                    </Show>
                </div>
                <div class="manage-wrap">
                    <div class="table-scroll">
                        <table class="table manage-table" data-ui="pages-table">
                            <thead>
                                <tr>
                                    <th scope="col">{t('web.studio.pages.path')}</th>
                                    <th scope="col">{t('web.studio.pages.title')}</th>
                                    <th scope="col">{t('web.studio.pages.layout')}</th>
                                    <th scope="col">{t('web.studio.pages.visible_to')}</th>
                                </tr>
                            </thead>
                            <tbody>
                                <For each={shown()}>
                                    {(p) => (
                                        <tr data-page={p.uri}>
                                            <th scope="row" class="manage-primary-cell">
                                                <div class="manage-cell-main">
                                                    <ManageThumb name={worded(p.title, p.title_key) || p.uri} category="structure" />
                                                    <div class="manage-copy">
                                                        <div class="manage-title">
                                                            <a href={`/studio/pages/${p.id}`} data-ui="page-link">
                                                                <code class="wrap">{p.uri}</code>
                                                            </a>
                                                        </div>
                                                        <Show when={p.system}>
                                                            <div class="manage-sub">
                                                                <span class="u-pill accent">{t('web.studio.pages.system')}</span>
                                                            </div>
                                                        </Show>
                                                    </div>
                                                </div>
                                            </th>
                                            <td data-label={t('web.studio.pages.title')}>{worded(p.title, p.title_key) || <span class="muted">{t('web.studio.pages.untitled')}</span>}</td>
                                            <td data-label={t('web.studio.pages.layout')}>{t(`web.studio.pages.layout.${p.layout}`)}</td>
                                            <td class="muted" data-label={t('web.studio.pages.visible_to')}>{p.visible_to?.length ? p.visible_to.join(', ') : t('web.studio.pages.everyone')}</td>
                                        </tr>
                                    )}
                                </For>
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
            <FormDialog open={adding()} title={t('web.studio.pages.new')} submit={t('web.studio.roles.create')} busy={busy()} error={error()} onSubmit={create} onClose={() => (setAdding(false), setError(null))} ui="page-new-form">
                <TextField name="uri" label={t('web.studio.pages.path')} help={t('web.studio.pages.path_help')} required maxlength={200} error={fieldText(error(), 'uri')} />
                <TextField name="title" label={t('web.studio.pages.title')} maxlength={200} error={fieldText(error(), 'title')} />
                <ChoiceControl
                    id="page-new-layout"
                    name="layout"
                    ui="page-new-layout"
                    label={t('web.studio.pages.layout')}
                    required
                    choices={Object.keys(LAYOUTS).map((l) => ({ value: l, label: t(`web.studio.pages.layout.${l}`) }))}
                    initial={Object.keys(LAYOUTS)[0]}
                />
            </FormDialog>
        </Waiting>
    );
}

/** A block being edited: its input and a key of its own, kept while it moves. */
type Block = BlockInput & { key: string };
type Draft = Omit<Schemas['PageInput'], 'blocks'> & { blocks: Block[] };

const inputOf = (d: Draft): Schemas['PageInput'] => ({ ...d, blocks: d.blocks.map(({ key: _, ...b }) => b) });
const draftOf = (p: Definition): Draft => ({
    uri: p.uri,
    layout: p.layout,
    title: p.title,
    title_key: p.title_key,
    visible_to: p.visible_to,
    section: p.section ?? null,
    submenu: p.submenu ?? null,
    actions_menu: p.actions_menu ?? null,
    icon: p.icon ?? null,
    cover_media_id: p.cover_media_id ?? null,
    design: {
        width: p.design.width ?? 'auto',
        sticky_columns: p.design.sticky_columns ?? true,
        side_fallback: p.design.side_fallback ?? 'above',
        padding_hidden_on: p.design.padding_hidden_on ?? [],
        gap_hidden_on: p.design.gap_hidden_on ?? [],
        guest_layout: p.design.guest_layout ?? null,
        header: p.design.header ?? emptyHeaderDesign(),
    },
    blocks: p.blocks.map(({ id, ...b }) => ({ ...b, key: String(id), params: b.params ?? {}, design: b.design ?? {}, enabled: b.enabled ?? true })),
});
let fresh = 0;

/** A new block's parameters: what its kind's schema requires, empty or as its default says. */
export function startingParams(schema: JsonSchema | undefined): Record<string, Json> {
    const out: Record<string, Json> = {};
    for (const name of schema?.required ?? []) {
        const field = schema?.properties?.[name];
        if (!field) continue;
        if (field.default !== undefined) out[name] = field.default as Json;
        else if (field.type === 'string') out[name] = '';
        else if (field.type === 'boolean') out[name] = false;
        else if (field.type === 'array') out[name] = [];
        else if (field.type === 'object') out[name] = {};
    }
    return out;
}

function PageEditor(props: { id: string }): JSX.Element {
    const page = load(() => get<Definition>(`/admin/layout/pages/${encodeURIComponent(props.id)}`));
    const meta = load(() =>
        Promise.all([
            get<BlockType[]>('/admin/layout/blocks'),
            get<SectionDef[]>('/admin/layout/sections'),
            get<MenuDef[]>('/admin/layout/menus'),
        ]),
    );
    return (
        <Waiting loaded={page}>
            <Waiting loaded={meta}>
                <For each={[page.data()!]}>
                    {(p) => (
                        <Builder
                            page={p}
                            types={meta.data()![0]}
                            sections={meta.data()![1]}
                            menus={meta.data()![2].filter((m) => m.kind === 'links').map((m) => m.name)}
                        />
                    )}
                </For>
            </Waiting>
        </Waiting>
    );
}

/** A page's builder. It keeps what it saved itself, so a save leaves the preview, the open block and the scroll where they are. */
function Builder(props: { page: Definition; types: BlockType[]; sections: SectionDef[]; menus: string[] }): JSX.Element {
    const navigate = useNavigate();
    const roles = useRoles();
    const [saved, setSaved] = createSignal<Draft>(draftOf(props.page));
    const stored = () => JSON.stringify(inputOf(saved()));
    const [draft, setDraft] = createSignal<Draft>(draftOf(props.page));
    const [coverUrl, setCoverUrl] = createSignal<string | null>(props.page.cover_image ?? null);
    const [open, setOpen] = createSignal<string | null>(null);
    const [moving, setMoving] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [sentKeys, setSentKeys] = createSignal<string[]>([]);
    const [local, setLocal] = createSignal<Record<string, Record<string, string>>>({});
    const [deleting, setDeleting] = createSignal(false);
    const [deleteBusy, setDeleteBusy] = createSignal(false);
    const [deleteError, setDeleteError] = createSignal<unknown>(null);
    const [addKind, setAddKind] = createSignal('');
    const [addCell, setAddCell] = createSignal('main');
    const changed = () => JSON.stringify(inputOf(draft())) !== stored();
    useUnsaved(changed);
    const editable = () => may(me(), 'updatePage');
    const cells = () => LAYOUTS[draft().layout];
    const typeOf = (kind: string) => props.types.find((b) => b.kind === kind);
    const inCell = (cell: string) => draft().blocks.filter((b) => b.cell === cell);
    const byKey = createMemo(() => new Map(draft().blocks.map((b) => [b.key, b])));
    const update = (change: Partial<Draft>) => setDraft({ ...draft(), ...change });
    const updateBlock = (key: string, change: Partial<Block>) => update({ blocks: draft().blocks.map((b) => (b.key === key ? { ...b, ...change } : b)) });
    /** una-rs's errors about the block `key`, by the field under it (`params.limit`). */
    const blockErrors = (key: string) => {
        const e = error();
        const i = sentKeys().indexOf(key);
        if (!(e instanceof Problem) || i < 0) return [];
        const prefix = `blocks[${i}].`;
        return e.errors.filter((x) => x.field.startsWith(prefix)).map((x) => ({ ...x, field: x.field.slice(prefix.length) }));
    };
    const blockName = (b: Block) => worded(b.title ?? '', b.title_key) || typeOf(b.kind)?.description || b.kind;
    /** Moves a block to `index` of `cell`, keeping the others' order. */
    const place = (key: string, cell: string, index: number) => {
        const block = draft().blocks.find((b) => b.key === key);
        if (!block) return;
        const rest = draft().blocks.filter((b) => b.key !== key);
        const others = rest.filter((b) => b.cell === cell);
        const at = Math.max(0, Math.min(others.length, index));
        const moved = { ...block, cell };
        // Before the block that will follow it, or after the cell's last.
        const before = others[at];
        const pos = before ? rest.indexOf(before) : rest.length;
        rest.splice(pos, 0, moved);
        update({ blocks: rest });
        refocus(`block-${key}`);
        announce(t('web.studio.move.moved', { position: at + 1, count: others.length + 1, place: cellWords(cell) }));
    };
    const step = (key: string, d: Direction) => {
        const block = draft().blocks.find((b) => b.key === key);
        if (!block) return;
        const list = inCell(block.cell);
        const i = list.indexOf(block);
        const c = cells().indexOf(block.cell);
        if (d === 'up' && i > 0) place(key, block.cell, i - 1);
        else if (d === 'down' && i < list.length - 1) place(key, block.cell, i + 1);
        else if (d === 'prev' && c > 0) place(key, cells()[c - 1], inCell(cells()[c - 1]).length);
        else if (d === 'next' && c < cells().length - 1) place(key, cells()[c + 1], inCell(cells()[c + 1]).length);
        else announce(t('web.studio.move.edge'));
    };
    const setLayout = (layout: Layout) => {
        const next = LAYOUTS[layout];
        // Blocks in a cell the new layout lacks go to its main cell.
        update({ layout, blocks: draft().blocks.map((b) => (next.includes(b.cell) ? b : { ...b, cell: 'main' })) });
    };
    const add = () => {
        const kind = addKind();
        if (!kind) return;
        const key = `new-${++fresh}`;
        const cell = cells().includes(addCell()) ? addCell() : 'main';
        update({ blocks: [...draft().blocks, { key, cell, kind, params: startingParams(typeOf(kind)?.params as JsonSchema | undefined), title: '', enabled: true, design: {} }] });
        openBlock(key);
        refocus(`block-${key}`);
        announce(t('web.studio.pages.added', { name: typeOf(kind)?.description ?? kind, place: cellWords(cell) }));
    };
    /**
     * The open block, when its parameters hold what its form refuses (`abc` for a number): that keeps the page
     * from being sent. Only the open block's count: a closed one's form is gone with what was typed in it, and its
     * parameters are the last ones it took; a removed block's are nothing.
     */
    const refusedHere = () => {
        const key = open();
        return key && byKey().has(key) && Object.keys(local()[key] ?? {}).length > 0 ? key : null;
    };
    const dropLocal = (key: string) => {
        if (!(key in local())) return;
        const { [key]: _, ...rest } = local();
        setLocal(rest);
    };
    /**
     * Opens the block `key` (or none). The block that was open lets go of what its form refused, since the form
     * goes with its panel: every way the panel moves (its toggle, Add, a refusal naming another block, a save) comes here.
     */
    const openBlock = (key: string | null) => {
        const was = open();
        if (was && was !== key) dropLocal(was);
        setOpen(key);
    };
    const save = async () => {
        if (busy() || !changed()) return;
        const refused = refusedHere();
        if (refused) {
            const field = document.querySelector<HTMLElement>('[data-ui="builder"] [data-ui="block-panel"] [aria-invalid="true"]');
            if (field) {
                field.focus();
                return;
            }
            // No field holds it: the form was drawn again (its block moved to another cell) from the parameters it
            // last took, which are what is sent.
            dropLocal(refused);
        }
        setBusy(true);
        setError(null);
        // What is sent, taken once: the viewer may go on typing while una-rs answers.
        const blocks = draft().blocks;
        const sent = blocks.map((b) => b.key);
        setSentKeys(sent);
        const body = inputOf(draft());
        const json = JSON.stringify(body);
        try {
            const answer = await send<Definition>('PUT', `/admin/layout/pages/${encodeURIComponent(props.page.id)}`, body);
            // The stored blocks keep the keys they were sent under, so no block's card is drawn again (its panel stays
            // open, its field keeps the focus) and a block's key means the same before and after.
            const next = draftOf(answer);
            next.blocks = keysAsSent(blocks, next.blocks);
            setSaved(next);
            setCoverUrl(answer.cover_image ?? null);
            // Typed while the save was on its way: kept, and still unsaved, since una-rs didn't get it.
            if (JSON.stringify(inputOf(draft())) === json) setDraft(structuredClone(next));
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (e) {
            showProblem(e, sent);
        } finally {
            setBusy(false);
        }
    };
    /** una-rs's refusal of the page as sent (a save's or a preview's): the first block it names opens, with its field. */
    const showProblem = (e: unknown, sent: string[]) => {
        setSentKeys(sent);
        setError(e);
        if (e instanceof Problem && e.errors.length > 0) {
            const at = e.errors.map((x) => /^blocks\[(\d+)\]/.exec(x.field)).find(Boolean);
            if (at) openBlock(sent[Number(at[1])] ?? null);
            requestAnimationFrame(() => document.querySelector<HTMLElement>('[data-ui="builder"] [aria-invalid="true"]')?.focus());
        }
    };
    const remove = () => {
        if (deleteBusy()) return;
        setDeleteBusy(true);
        setDeleteError(null);
        void send('DELETE', `/admin/layout/pages/${encodeURIComponent(props.page.id)}`)
            .then(() => {
                setSaved(draft());
                setDeleting(false);
                notify({ title: t('web.studio.pages.deleted'), kind: 'success' });
                navigate('/studio/pages');
            })
            .catch(setDeleteError)
            .finally(() => setDeleteBusy(false));
    };
    return (
        <div class="builder stack" data-ui="builder" data-page={saved().uri}>
            <p>
                <a href="/studio/pages" data-ui="pages-back">
                    {t('web.studio.pages.all')}
                </a>
            </p>
            <section class="card" aria-labelledby="page-title">
                <div class="toolbar">
                    <h2 id="page-title" class="card-title grow">
                        <code class="wrap">{saved().uri}</code>
                        <Show when={props.page.system}>
                            {' '}
                            <span class="chip">{t('web.studio.pages.system')}</span>
                        </Show>
                    </h2>
                    <Show when={!/\{/.test(saved().uri)}>
                        <a class="button small" href={saved().uri} target="_blank" rel="noopener" data-ui="page-open">
                            {t('web.studio.pages.open')}
                        </a>
                    </Show>
                </div>
                <div class="field-row">
                    <PlainField label={t('web.studio.pages.path')} help={props.page.system ? t('web.studio.pages.system_path') : t('web.studio.pages.path_help')} value={draft().uri} readonly={props.page.system || !editable()} error={fieldText(error(), 'uri')} onInput={(uri) => update({ uri })} ui="page-uri" />
                    <PlainField label={t('web.studio.pages.title')} value={draft().title ?? ''} readonly={!editable()} error={fieldText(error(), 'title')} onInput={(title) => update({ title })} ui="page-title" />
                    <PlainField label={t('web.studio.pages.title_key')} help={t('web.studio.pages.key_help')} value={draft().title_key ?? ''} readonly={!editable()} error={fieldText(error(), 'title_key')} onInput={(k) => update({ title_key: k.trim() || null })} ui="page-title-key" />
                </div>
                <RolePicker label={t('web.studio.pages.who_opens')} roles={roles} value={draft().visible_to ?? null} onChange={(visible_to) => update({ visible_to })} error={fieldText(error(), 'visible_to')} ui="page-roles" />
                <div class="field-row">
                    <ChoiceControl
                        id="page-section"
                        ui="page-section"
                        label={t('web.studio.pages.section')}
                        disabled={!editable()}
                        choices={[
                            { value: '', label: t('web.studio.pages.section_none') },
                            ...props.sections.map((s) => ({ value: s.name, label: `${worded(s.title, s.title_key) || s.name} (${s.name})` })),
                        ]}
                        value={draft().section ?? ''}
                        onChange={(v) => update({ section: v || null })}
                        error={fieldText(error(), 'section')}
                    />
                    <Show when={draft().section}>
                        {(sec) => (
                            <div class="ui-field">
                                <span class="ui-label">&nbsp;</span>
                                <a class="button small" href={`/studio/pages/section/${encodeURIComponent(sec())}`} data-ui="page-section-edit">
                                    {t('web.studio.pages.section_edit')}
                                </a>
                            </div>
                        )}
                    </Show>
                </div>
                <LayoutSelector
                    layout={draft().layout}
                    design={draft().design ?? { inherit_section_layout: true, width: 'auto', sticky_columns: true, side_fallback: 'above', padding_hidden_on: [], gap_hidden_on: [], guest_layout: null, header: emptyHeaderDesign() }}
                    section={(() => {
                        const sec = props.sections.find((s) => s.name === draft().section);
                        return sec ? { name: sec.name, title: worded(sec.title, sec.title_key) || sec.name, layout: sec.layout } : null;
                    })()}
                    editable={editable()}
                    onLayoutChange={setLayout}
                    onDesignChange={(design) => update({ design })}
                />
                <HeaderSettingsFields
                    mode="page"
                    editable={editable()}
                    menus={props.menus}
                    submenu={draft().submenu ?? null}
                    actionsMenu={draft().actions_menu ?? null}
                    icon={draft().icon ?? null}
                    coverMediaId={draft().cover_media_id ?? null}
                    coverPreviewUrl={coverUrl()}
                    header={draft().design?.header ?? emptyHeaderDesign()}
                    error={error()}
                    prefix="design.header"
                    onSubmenu={(submenu) => update({ submenu })}
                    onActionsMenu={(actions_menu) => update({ actions_menu })}
                    onIcon={(icon) => update({ icon })}
                    onCover={(cover_media_id, preview) => {
                        update({ cover_media_id });
                        setCoverUrl(preview);
                    }}
                    onHeader={(patch) =>
                        update({
                            design: {
                                ...draft().design,
                                header: { ...(draft().design?.header ?? emptyHeaderDesign()), ...patch },
                            },
                        })
                    }
                />
            </section>
            <section class="card" aria-labelledby="blocks-title">
                <h2 id="blocks-title" class="card-title">
                    {t('web.studio.pages.blocks')}
                </h2>
                <p class="muted">{t('web.studio.pages.blocks_how')}</p>
                <Show
                    when={(() => {
                        const sec = props.sections.find((s) => s.name === draft().section);
                        const sl = sec?.layout;
                        if (!sl || draft().design?.inherit_section_layout === false || sl.layout === draft().layout) return null;
                        return { section: worded(sec!.title, sec!.title_key) || sec!.name, layout: t(`web.studio.pages.layout.${sl.layout}`) };
                    })()}
                >
                    {(note) => <p class="muted small">{t('web.studio.pages.layout_inherited_blocks_note', note())}</p>}
                </Show>
                <Show when={fieldText(error(), 'blocks')}>{(text) => <p class="form-error">{text()}</p>}</Show>
                <MoveHow />
                <div class={`cells ${draft().layout}`} data-ui="cells">
                    <For each={cells()}>
                        {(cell, c) => (
                            <section
                                class="cell"
                                data-cell={cell}
                                data-ui="cell"
                                aria-label={cellWords(cell)}
                                onDragOver={(e) => {
                                    if (dragged()?.startsWith('block-')) e.preventDefault();
                                }}
                                onDrop={(e) => {
                                    const from = dragged();
                                    if (!from?.startsWith('block-') || (e.target as HTMLElement).closest('[data-item]')) return;
                                    e.preventDefault();
                                    place(from.slice(6), cell, inCell(cell).filter((b) => `block-${b.key}` !== from).length);
                                }}
                            >
                                <h3 class="cell-name">{cellWords(cell)}</h3>
                                <ol class="block-list">
                                    <For each={inCell(cell).map((x) => x.key)}>
                                        {(key) => (
                                            <Show when={byKey().get(key)}>
                                                {(b) => (
                                            <BlockCard
                                                block={b()}
                                                type={typeOf(b().kind)}
                                                name={blockName(b())}
                                                open={open() === key}
                                                moving={moving() === key}
                                                editable={editable()}
                                                roles={roles}
                                                errors={blockErrors(key)}
                                                prev={c() > 0 ? t('web.studio.move.to', { place: cellWords(cells()[c() - 1]) }) : null}
                                                next={c() < cells().length - 1 ? t('web.studio.move.to', { place: cellWords(cells()[c() + 1]) }) : null}
                                                onOpen={() => {
                                                    // Closing a block's panel lets go of what its form refused, with the form.
                                                    if (open() === key) dropLocal(key);
                                                    openBlock(open() === key ? null : key);
                                                }}
                                                onPick={(on) => setMoving(on ? key : null)}
                                                onMove={(d) => step(key, d)}
                                                onDrop={(e, target) => {
                                                    const from = dragged();
                                                    if (!from?.startsWith('block-') || from === `block-${key}`) return;
                                                    e.preventDefault();
                                                    e.stopPropagation();
                                                    const list = inCell(cell).filter((x) => `block-${x.key}` !== from).map((x) => x.key);
                                                    place(from.slice(6), cell, list.indexOf(key) + (afterHalf(e, target) ? 1 : 0));
                                                }}
                                                onChange={(change) => updateBlock(key, change)}
                                                onLocal={(problems) => setLocal({ ...local(), [key]: problems })}
                                                onRemove={() => {
                                                    const name = blockName(b());
                                                    update({ blocks: draft().blocks.filter((x) => x.key !== key) });
                                                    dropLocal(key);
                                                    if (open() === key) setOpen(null);
                                                    announce(t('web.studio.pages.removed', { name }));
                                                    requestAnimationFrame(() => document.querySelector<HTMLElement>('[data-ui="block-add-kind"] [data-ui="select-trigger"]')?.focus());
                                                }}
                                            />
                                                )}
                                            </Show>
                                        )}
                                    </For>
                                </ol>
                                <Show when={inCell(cell).length === 0}>
                                    <p class="muted cell-empty">{t('web.studio.pages.cell_empty')}</p>
                                </Show>
                            </section>
                        )}
                    </For>
                </div>
                <Show when={editable()}>
                    <div class="toolbar block-add">
                        <ChoiceControl
                            id="block-add-kind"
                            ui="block-add-kind"
                            class="grow"
                            label={t('web.studio.pages.add_kind')}
                            required
                            placeholder={t('web.studio.accounts.choose')}
                            choices={[...new Set(props.types.map((b) => b.module))].sort().flatMap((m) =>
                                props.types
                                    .filter((b) => b.module === m)
                                    .map((b) => ({ value: b.kind, label: `${b.description} (${b.kind})`, group: has(`web.studio.module.${m}`) ? t(`web.studio.module.${m}`) : m })),
                            )}
                            value={addKind()}
                            onChange={setAddKind}
                        />
                        <ChoiceControl
                            id="block-add-cell"
                            ui="block-add-cell"
                            label={t('web.studio.pages.add_cell')}
                            required
                            choices={cells().map((c) => ({ value: c, label: cellWords(c) }))}
                            value={cells().includes(addCell()) ? addCell() : 'main'}
                            onChange={setAddCell}
                        />
                        <button type="button" class="button" data-ui="block-add" aria-disabled={!addKind() ? 'true' : undefined} onClick={add}>
                            {t('web.studio.pages.add')}
                        </button>
                    </div>
                </Show>
            </section>
            <Preview
                draft={() => inputOf(draft())}
                uri={() => draft().uri}
                onProblem={(e) => showProblem(e, draft().blocks.map((b) => b.key))}
                onResolved={() => setError(null)}
            />
            <Show when={editable()}>
                <div class="actions start sticky-actions card">
                    <button type="button" class="button primary" data-ui="page-save" aria-disabled={busy() || !changed() ? 'true' : undefined} onClick={() => void save()}>
                        {t('web.save')}
                    </button>
                    <button
                        type="button"
                        class="button"
                        data-ui="page-undo"
                        aria-disabled={!changed() ? 'true' : undefined}
                        onClick={() => {
                            if (!changed()) return;
                            setDraft(structuredClone(saved()));
                            // Closed, so a block's parameters are drawn again from what is stored when it opens.
                            setOpen(null);
                            setError(null);
                            setLocal({});
                        }}
                    >
                        {t('web.studio.settings.undo')}
                    </button>
                    <Show when={changed()}>
                        <span class="muted" role="status" data-ui="page-unsaved">
                            {t('web.studio.settings.unsaved')}
                        </span>
                    </Show>
                    <ProblemNote error={error() instanceof Problem && (error() as Problem).errors.length > 0 ? null : error()} ui="page-error" />
                    <Show when={!props.page.system && may(me(), 'deletePage')}>
                        <button type="button" class="button grow-start" data-ui="page-delete" onClick={() => setDeleting(true)}>
                            {t('web.studio.pages.delete')}
                        </button>
                    </Show>
                </div>
            </Show>
            <FormDialog open={deleting()} title={t('web.studio.pages.delete_named', { page: saved().uri })} description={t('web.studio.pages.delete_sure')} submit={t('web.studio.roles.delete')} danger busy={deleteBusy()} error={deleteError()} onSubmit={remove} onClose={() => setDeleting(false)} ui="page-delete-form">
                <></>
            </FormDialog>
        </div>
    );
}

function BlockCard(props: {
    block: Block;
    type: BlockType | undefined;
    name: string;
    open: boolean;
    moving: boolean;
    editable: boolean;
    roles: ReturnType<typeof useRoles>;
    errors: Schemas['FieldError'][];
    prev: string | null;
    next: string | null;
    onOpen: () => void;
    onPick: (on: boolean) => void;
    onMove: (d: Direction) => void;
    onDrop: (e: DragEvent, target: HTMLElement) => void;
    onChange: (change: Partial<Block>) => void;
    onLocal: (problems: Record<string, string>) => void;
    onRemove: () => void;
}): JSX.Element {
    const b = () => props.block;
    const design = () => (b().design ?? {}) as Schemas['BlockDesign'];
    const setDesign = (change: Partial<Schemas['BlockDesign']>) => props.onChange({ design: { ...design(), ...change } });
    const err = (field: string) => {
        const e = props.errors.find((x) => x.field === field);
        return e ? (has(`problem.${e.code}`) ? t(`problem.${e.code}`) : t('web.problem.field', { code: e.code })) : null;
    };
    const paramErrors = () => props.errors.filter((x) => x.field.startsWith('params.')).map((x) => ({ ...x, field: x.field.slice(7) }));
    const panel = `block-panel-${b().key}`;
    const summary = () =>
        [
            b().enabled === false ? t('web.studio.pages.off') : '',
            b().url_overrides ? t('web.studio.pages.url_overrides_on') : '',
            b().visible_to?.length ? t('web.studio.pages.for_roles', { roles: b().visible_to!.join(', ') }) : '',
            b().platforms?.length ? b().platforms!.map((p) => t(`web.studio.pages.platform.${p}`)).join(', ') : '',
            design().hidden_on?.length ? t('web.studio.pages.hidden_on', { screens: design().hidden_on!.map((s) => t(`web.studio.pages.screen.${s}`)).join(', ') }) : '',
        ].filter(Boolean);
    return (
        <li
            class="block-card"
            data-item
            data-ui="block"
            data-kind={b().kind}
            data-key={b().key}
            data-moving={props.moving ? 'true' : undefined}
            data-invalid={props.errors.length ? 'true' : undefined}
            onDragOver={(e) => {
                if (dragged()?.startsWith('block-')) e.preventDefault();
            }}
            onDrop={(e) => props.onDrop(e, e.currentTarget)}
        >
            <div class="block-head">
                <Show when={props.editable}>
                    <MoveHandle id={`block-${b().key}`} label={t('web.studio.move.named', { name: props.name })} moving={props.moving} onPick={props.onPick} onMove={props.onMove} prev={props.prev} next={props.next} />
                </Show>
                <button type="button" class="button link block-name" aria-expanded={props.open ? 'true' : 'false'} aria-controls={panel} data-ui="block-open" onClick={() => props.onOpen()}>
                    <strong>{props.name}</strong>
                    <code class="muted">{b().kind}</code>
                </button>
                <Show when={summary().length > 0}>
                    <span class="chips">
                        <For each={summary()}>{(s) => <span class="chip">{s}</span>}</For>
                    </span>
                </Show>
                <Show when={props.errors.length > 0}>
                    <span class="chip warn">{t('web.studio.pages.has_errors')}</span>
                </Show>
            </div>
            <Show when={props.open}>
                <div class="block-panel stack" id={panel} data-ui="block-panel">
                    <Show when={props.type}>{(ty) => <p class="muted">{ty().description}</p>}</Show>
                    <Show when={err('kind')}>{(text) => <p class="form-error">{text()}</p>}</Show>
                    <label class="ui-field inline">
                        <input type="checkbox" role="switch" class="ui-switch" checked={b().enabled !== false} disabled={!props.editable} onChange={(e) => props.onChange({ enabled: e.currentTarget.checked })} data-ui="block-enabled" />
                        <span class="ui-label">{t('web.studio.pages.shown')}</span>
                    </label>
                    <Show when={props.type?.endpoint}>
                        <label class="ui-field inline">
                            <input type="checkbox" role="switch" class="ui-switch" checked={b().url_overrides === true} disabled={!props.editable} onChange={(e) => props.onChange({ url_overrides: e.currentTarget.checked })} data-ui="block-url-overrides" />
                            <span class="ui-label">{t('web.studio.pages.url_overrides')}</span>
                        </label>
                        <p class="muted">{t('web.studio.pages.url_overrides_help')}</p>
                    </Show>
                    <div class="field-row">
                        <PlainField label={t('web.studio.pages.title')} value={b().title ?? ''} readonly={!props.editable} error={err('title')} onInput={(title) => props.onChange({ title })} ui="block-title" />
                        <PlainField label={t('web.studio.pages.title_key')} help={t('web.studio.pages.key_help')} value={b().title_key ?? ''} readonly={!props.editable} error={err('title_key')} onInput={(k) => props.onChange({ title_key: k.trim() || null })} ui="block-title-key" />
                    </div>
                    <div class="field-row">
                        <PlainField label={t('web.studio.pages.description')} value={b().description ?? ''} readonly={!props.editable} error={err('description')} onInput={(description) => props.onChange({ description })} />
                        <PlainField label={t('web.studio.pages.icon')} help={t('web.studio.pages.icon_help')} value={b().icon ?? ''} readonly={!props.editable} error={err('icon')} onInput={(i) => props.onChange({ icon: i.trim() || null })} />
                        <PlainField label={t('web.studio.pages.header_icon')} value={b().header_icon ?? ''} readonly={!props.editable} error={err('header_icon')} onInput={(i) => props.onChange({ header_icon: i.trim() || null })} />
                    </div>
                    <RolePicker label={t('web.studio.pages.who_sees')} roles={props.roles} value={b().visible_to ?? null} onChange={(visible_to) => props.onChange({ visible_to })} error={err('visible_to')} ui="block-roles" />
                    <div class="field-row">
                        <PlatformPicker value={b().platforms} onChange={(platforms) => props.onChange({ platforms })} />
                        <ScreenPicker label={t('web.studio.pages.hidden_on_screens')} value={design().hidden_on ?? []} onChange={(hidden_on) => setDesign({ hidden_on })} ui="block-hidden-on" />
                    </div>
                    <fieldset class="setting-group">
                        <legend>{t('web.studio.pages.frame')}</legend>
                        <label class="ui-field inline">
                            <input type="checkbox" role="switch" class="ui-switch" checked={!design().frame} onChange={(e) => setDesign({ frame: e.currentTarget.checked ? null : { title: true, bg: true, padding: true } })} data-ui="block-frame-default" />
                            <span class="ui-label">{t('web.studio.pages.frame_default')}</span>
                        </label>
                        <Show when={design().frame}>
                            {(f) => (
                                <div class="checks">
                                    <For each={['title', 'bg', 'padding'] as const}>
                                        {(part) => (
                                            <label class="check">
                                                <input type="checkbox" checked={f()[part]} onChange={(e) => setDesign({ frame: { ...f(), [part]: e.currentTarget.checked } })} />
                                                {t(`web.studio.pages.frame.${part}`)}
                                            </label>
                                        )}
                                    </For>
                                </div>
                            )}
                        </Show>
                        <div class="field-row">
                            <ScreenPicker label={t('web.studio.pages.title_hidden_on')} value={design().title_hidden_on ?? []} onChange={(title_hidden_on) => setDesign({ title_hidden_on })} />
                            <ScreenPicker label={t('web.studio.pages.bg_hidden_on')} value={design().bg_hidden_on ?? []} onChange={(bg_hidden_on) => setDesign({ bg_hidden_on })} />
                            <ScreenPicker label={t('web.studio.pages.padding_hidden_on')} value={design().padding_hidden_on ?? []} onChange={(padding_hidden_on) => setDesign({ padding_hidden_on })} />
                        </div>
                        <div class="field-row">
                            <Show when={props.type?.paged}>
                                <ChoiceControl
                                    id={`${panel}-view`}
                                    ui="block-view"
                                    label={t('web.studio.pages.view')}
                                    required
                                    choices={[
                                        { value: 'list', label: t('web.studio.pages.view.list') },
                                        { value: 'row', label: t('web.studio.pages.view.row') },
                                    ]}
                                    value={design().view === 'row' ? 'row' : 'list'}
                                    onChange={(v) => setDesign({ view: v === 'row' ? 'row' : null })}
                                />
                            </Show>
                            <PlainField label={t('web.studio.pages.more_path')} help={t('web.studio.pages.more_path_help')} value={design().more_path ?? ''} readonly={!props.editable} error={err('design.more_path')} onInput={(p) => setDesign({ more_path: p.trim() || null })} />
                        </div>
                    </fieldset>
                    <Show when={props.type && Object.keys(((props.type.params ?? {}) as JsonSchema).properties ?? {}).length > 0}>
                        <fieldset class="setting-group" data-ui="block-params">
                            <legend>{t('web.studio.pages.params')}</legend>
                            <Show when={err('params')}>{(text) => <p class="form-error">{text()}</p>}</Show>
                            <SchemaForm
                                group={`block.${b().kind}`}
                                schema={props.type!.params as JsonSchema}
                                value={(b().params ?? {}) as Record<string, Json>}
                                onChange={(params) => props.onChange({ params })}
                                errors={paramErrors()}
                                onLocal={props.onLocal}
                                locked={() => !props.editable}
                            />
                        </fieldset>
                    </Show>
                    <Show when={props.editable}>
                        <div class="actions start">
                            <button type="button" class="button small" data-ui="block-remove" onClick={() => props.onRemove()}>
                                {t('web.studio.pages.remove')}
                            </button>
                        </div>
                    </Show>
                </div>
            </Show>
        </li>
    );
}

/** How the page resolves as it is being edited, before it is saved (`previewPage`). */
function Preview(props: { draft: () => Schemas['PageInput']; uri: () => string; onProblem: (e: unknown) => void; onResolved: () => void }): JSX.Element {
    const [path, setPath] = createSignal('');
    const [guest, setGuest] = createSignal(false);
    const [platform, setPlatform] = createSignal<Platform>('web');
    const [result, setResult] = createSignal<Resolved | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const run = async () => {
        setBusy(true);
        setError(null);
        try {
            const at = path().trim() || (/\{/.test(props.uri()) ? null : props.uri());
            setResult(await send<Resolved>('POST', '/admin/layout/preview', { page: props.draft(), path: at, platform: platform(), as_guest: guest() }));
            props.onResolved();
            requestAnimationFrame(() => document.getElementById('preview-result')?.focus());
        } catch (e) {
            setResult(null);
            setError(e);
            // What una-rs refused in the page shows at the blocks and fields it names, as a save's would.
            props.onProblem(e);
        } finally {
            setBusy(false);
        }
    };
    const count = (data: unknown) => (data && typeof data === 'object' && Array.isArray((data as { items?: unknown[] }).items) ? (data as { items: unknown[] }).items.length : null);
    return (
        <section class="card" aria-labelledby="preview-title" data-ui="preview">
            <h2 id="preview-title" class="card-title">
                {t('web.studio.pages.preview')}
            </h2>
            <p class="muted">{t('web.studio.pages.preview_about')}</p>
            <div class="filters">
                <label class="ui-field grow">
                    <span class="ui-label">{t('web.studio.pages.preview_path')}</span>
                    <input class="ui-input small" value={path()} onInput={(e) => setPath(e.currentTarget.value)} placeholder={props.uri()} data-ui="preview-path" />
                </label>
                <ChoiceControl
                    id="preview-platform"
                    ui="preview-platform"
                    label={t('web.studio.pages.platforms')}
                    required
                    size="small"
                    choices={PLATFORMS.map((p) => ({ value: p, label: t(`web.studio.pages.platform.${p}`) }))}
                    value={platform()}
                    onChange={(p) => setPlatform(p as Platform)}
                />
                <label class="ui-field inline">
                    <input type="checkbox" role="switch" class="ui-switch" checked={guest()} onChange={(e) => setGuest(e.currentTarget.checked)} data-ui="preview-guest" />
                    <span class="ui-label">{t('web.studio.pages.as_guest')}</span>
                </label>
                <button type="button" class="button small" data-ui="preview-run" aria-disabled={busy() ? 'true' : undefined} onClick={() => !busy() && void run()}>
                    {t('web.studio.pages.preview_run')}
                </button>
            </div>
            <ProblemNote error={error()} ui="preview-error" />
            <Show when={result()}>
                {(r) => (
                    <div id="preview-result" tabindex="-1" class={`cells ${r().layout} preview`} data-ui="preview-result" aria-label={t('web.studio.pages.preview')}>
                        <For each={r().cells}>
                            {(cell) => (
                                <section class="cell" aria-label={cellWords(cell.name)}>
                                    <h3 class="cell-name">{cellWords(cell.name)}</h3>
                                    <Show when={cell.blocks.length > 0} fallback={<p class="muted">{t('web.studio.pages.cell_empty')}</p>}>
                                        <ol class="block-list">
                                            <For each={cell.blocks}>
                                                {(block) => (
                                                    <li class="block-card" data-ui="preview-block" data-kind={block.kind}>
                                                        <strong>{worded(block.title, block.title_key) || humanize(block.kind)}</strong> <code class="muted">{block.kind}</code>
                                                        <Show when={block.error}>{(e) => <span class="chip warn">{t('web.studio.pages.block_failed', { code: e().code ?? String(e().status) })}</span>}</Show>
                                                        <Show when={!block.error && count('data' in block ? block.data : null) !== null}>
                                                            <span class="chip">{t('web.studio.pages.items', { count: count('data' in block ? block.data : null) ?? 0 })}</span>
                                                        </Show>
                                                    </li>
                                                )}
                                            </For>
                                        </ol>
                                    </Show>
                                </section>
                            )}
                        </For>
                    </div>
                )}
            </Show>
        </section>
    );
}

