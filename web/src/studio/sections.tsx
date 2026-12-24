/**
 * Studio > Pages and menus > Sections (`listPageSections`, `putPageSection`,
 * `deletePageSection`) and the shared Header & Cover field group used by
 * both the Section Editor and the Page Builder.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { send } from '../app/send';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import { can, me } from '../app/session';
import { coverCrop } from '../compose/crop';
import { upload } from '../compose/upload';
import { ChoiceControl } from '../ui/form-controls';
import { InlineSwitch } from '../ui/switch';
import { may } from './access';
import { focusInvalid, FormDialog, TextField } from './dialogs';
import { LayoutSelector } from './layout-selector';
import { load, ProblemNote, Waiting } from './load';
import { PlainField, ScreenPicker, worded } from './pickers';
import { useUnsaved } from './unsaved';

type SectionDef = Schemas['SectionDefinition'];
type SectionInput = Schemas['SectionInput'];
type SectionLayout = Schemas['SectionLayout'];
type PageDesign = Schemas['PageDesign'];
type HeaderDesign = Schemas['HeaderDesign'];
type Audience = Schemas['HeaderAudience'];
type TabVariant = Schemas['TabVariant'];
type TabSize = Schemas['TabSize'];
type MenuDef = Schemas['MenuDefinition'];

const AUDIENCES: Audience[] = ['off', 'all', 'guests', 'members'];
const TAB_VARIANTS: TabVariant[] = ['underline', 'capsule'];
const TAB_SIZES: TabSize[] = ['md', 'sm'];
const MAX_ACTION_CHOICES = ['0', '1', '2', '3', '4', '5', '6'];

export function emptyHeaderDesign(): HeaderDesign {
    return {
        cover: null,
        cover_hidden_on: null,
        title_show: null,
        title_hidden_on: null,
        cover_title: null,
        cover_title_key: null,
        icon_show: null,
        submenu_disabled: false,
        actions_disabled: false,
        tabs_variant: null,
        tabs_size: null,
        actions_max_visible: null,
        search_scope: null,
        breadcrumbs: false,
    };
}

/** Shared Header & Cover configuration controls for both Sections (defaults) and Pages (overrides). */
export function HeaderSettingsFields(props: {
    mode: 'section' | 'page';
    editable: boolean;
    menus: string[];
    submenu: string | null;
    actionsMenu: string | null;
    icon: string | null;
    coverMediaId: string | null;
    coverPreviewUrl: string | null;
    header: HeaderDesign;
    error: unknown;
    prefix?: string;
    onSubmenu: (v: string | null) => void;
    onActionsMenu: (v: string | null) => void;
    onIcon: (v: string | null) => void;
    onCover: (mediaId: string | null, previewUrl: string | null) => void;
    onHeader: (patch: Partial<HeaderDesign>) => void;
}): JSX.Element {
    const [uploading, setUploading] = createSignal(false);
    let fileInput: HTMLInputElement | undefined;
    let pick: HTMLButtonElement | undefined;
    const crop = coverCrop();
    const inheritLabel = () => (props.mode === 'page' ? t('web.studio.pages.inherit_section') : t('web.studio.pages.section_none'));
    const field = (name: string) => (props.prefix ? `${props.prefix}.${name}` : name);

    const menuChoices = () => [
        { value: '', label: inheritLabel() },
        ...props.menus.map((m) => ({ value: m, label: m })),
    ];

    const audienceChoices = () => [
        ...(props.mode === 'page' ? [{ value: '', label: t('web.studio.pages.inherit_section') }] : []),
        ...AUDIENCES.map((a) => ({ value: a, label: t(`web.studio.pages.audience.${a}`) })),
    ];

    const onFileChange = async (e: Event) => {
        const input = e.currentTarget as HTMLInputElement;
        const chosen = input.files?.[0];
        input.value = '';
        const file = chosen && (await crop.ask(chosen, pick));
        if (!file) return;
        setUploading(true);
        try {
            const media = await upload(file, () => {}).done;
            props.onCover(media.id, media.url);
        } catch (err) {
            const text = problemText(err);
            if (text) notify({ title: text, kind: 'error' });
        } finally {
            setUploading(false);
        }
    };

    const iconShowVal = () => (props.header.icon_show === true ? 'yes' : props.header.icon_show === false ? 'no' : '');

    return (
        <fieldset class="setting-group stack" data-ui="header-settings">
            <legend>{t('web.studio.pages.header')}</legend>

            <div class="field-row">
                <PlainField
                    label={t('web.studio.pages.icon')}
                    help={t('web.studio.pages.icon_help')}
                    value={props.icon ?? ''}
                    readonly={!props.editable}
                    error={fieldText(props.error, 'icon')}
                    onInput={(v) => props.onIcon(v.trim() || null)}
                    ui="header-icon"
                />
                <ChoiceControl
                    id={`hdr-icon-show-${props.mode}`}
                    ui="header-icon-show"
                    label={t('web.studio.pages.icon_show')}
                    disabled={!props.editable}
                    choices={[
                        { value: '', label: t('web.studio.pages.icon_show.default') },
                        { value: 'yes', label: t('web.studio.pages.icon_show.yes') },
                        { value: 'no', label: t('web.studio.pages.icon_show.no') },
                    ]}
                    value={iconShowVal()}
                    onChange={(v) => props.onHeader({ icon_show: v === 'yes' ? true : v === 'no' ? false : null })}
                />
                <PlainField
                    label={t('web.studio.pages.search_scope')}
                    help={t('web.studio.pages.search_scope_help')}
                    value={props.header.search_scope ?? ''}
                    readonly={!props.editable}
                    error={fieldText(props.error, field('search_scope'))}
                    onInput={(v) => props.onHeader({ search_scope: v.trim() || null })}
                    ui="header-search-scope"
                />
            </div>

            <div class="field-row">
                <ChoiceControl
                    id={`hdr-submenu-${props.mode}`}
                    ui="header-submenu"
                    label={t('web.studio.pages.submenu')}
                    disabled={!props.editable}
                    choices={menuChoices()}
                    value={props.submenu ?? ''}
                    onChange={(v) => props.onSubmenu(v || null)}
                    error={fieldText(props.error, 'submenu')}
                />
                <ChoiceControl
                    id={`hdr-tabs-variant-${props.mode}`}
                    ui="header-tabs-variant"
                    label={t('web.studio.pages.tabs_variant')}
                    disabled={!props.editable}
                    choices={[
                        ...(props.mode === 'page' ? [{ value: '', label: t('web.studio.pages.inherit_section') }] : []),
                        ...TAB_VARIANTS.map((v) => ({ value: v, label: t(`web.studio.pages.tabs_variant.${v}`) })),
                    ]}
                    value={props.header.tabs_variant ?? (props.mode === 'section' ? 'underline' : '')}
                    onChange={(v) => props.onHeader({ tabs_variant: (v || null) as TabVariant | null })}
                />
                <ChoiceControl
                    id={`hdr-tabs-size-${props.mode}`}
                    ui="header-tabs-size"
                    label={t('web.studio.pages.tabs_size')}
                    disabled={!props.editable}
                    choices={[
                        ...(props.mode === 'page' ? [{ value: '', label: t('web.studio.pages.inherit_section') }] : []),
                        ...TAB_SIZES.map((s) => ({ value: s, label: t(`web.studio.pages.tabs_size.${s}`) })),
                    ]}
                    value={props.header.tabs_size ?? (props.mode === 'section' ? 'md' : '')}
                    onChange={(v) => props.onHeader({ tabs_size: (v || null) as TabSize | null })}
                />
            </div>

            <div class="field-row">
                <ChoiceControl
                    id={`hdr-actions-${props.mode}`}
                    ui="header-actions-menu"
                    label={t('web.studio.pages.actions_menu')}
                    disabled={!props.editable}
                    choices={menuChoices()}
                    value={props.actionsMenu ?? ''}
                    onChange={(v) => props.onActionsMenu(v || null)}
                    error={fieldText(props.error, 'actions_menu')}
                />
                <ChoiceControl
                    id={`hdr-actions-max-${props.mode}`}
                    ui="header-actions-max"
                    label={t('web.studio.pages.actions_max_visible')}
                    help={t('web.studio.pages.actions_max_visible_help')}
                    disabled={!props.editable}
                    choices={[
                        ...(props.mode === 'page' ? [{ value: '', label: t('web.studio.pages.inherit_section') }] : []),
                        ...MAX_ACTION_CHOICES.map((n) => ({ value: n, label: n })),
                    ]}
                    value={props.header.actions_max_visible != null ? String(props.header.actions_max_visible) : props.mode === 'section' ? '3' : ''}
                    onChange={(v) => props.onHeader({ actions_max_visible: v === '' ? null : Number(v) })}
                />
            </div>

            <div class="field-row">
                <ChoiceControl
                    id={`hdr-title-show-${props.mode}`}
                    ui="header-title-show"
                    label={t('web.studio.pages.title_show')}
                    disabled={!props.editable}
                    choices={audienceChoices()}
                    value={props.header.title_show ?? (props.mode === 'section' ? 'all' : '')}
                    onChange={(v) => props.onHeader({ title_show: (v || null) as Audience | null })}
                />
                <ChoiceControl
                    id={`hdr-cover-${props.mode}`}
                    ui="header-cover"
                    label={t('web.studio.pages.cover')}
                    disabled={!props.editable}
                    choices={audienceChoices()}
                    value={props.header.cover ?? (props.mode === 'section' ? 'off' : '')}
                    onChange={(v) => props.onHeader({ cover: (v || null) as Audience | null })}
                />
                <Show when={props.mode === 'page'}>
                    <PlainField
                        label={t('web.studio.pages.cover_title')}
                        value={props.header.cover_title ?? ''}
                        readonly={!props.editable}
                        error={fieldText(props.error, field('cover_title'))}
                        onInput={(v) => props.onHeader({ cover_title: v.trim() || null })}
                        ui="header-cover-title"
                    />
                </Show>
            </div>

            <div class="field-row">
                <ScreenPicker
                    label={t('web.studio.pages.title_hide_on')}
                    value={props.header.title_hidden_on ?? []}
                    onChange={(v) => props.onHeader({ title_hidden_on: v.length ? v : null })}
                    ui="header-title-hidden"
                />
                <ScreenPicker
                    label={t('web.studio.pages.cover_hidden_on')}
                    value={props.header.cover_hidden_on ?? []}
                    onChange={(v) => props.onHeader({ cover_hidden_on: v.length ? v : null })}
                    ui="header-cover-hidden"
                />
            </div>

            <Show when={props.mode === 'page'}>
                <div class="field-row">
                    <label class="ui-field inline">
                        <input
                            type="checkbox"
                            role="switch"
                            class="ui-switch"
                            checked={!!props.header.breadcrumbs}
                            disabled={!props.editable}
                            onChange={(e) => props.onHeader({ breadcrumbs: e.currentTarget.checked })}
                            data-ui="header-breadcrumbs"
                        />
                        <span class="ui-label">{t('web.studio.pages.breadcrumbs')}</span>
                    </label>
                    <label class="ui-field inline">
                        <input
                            type="checkbox"
                            role="switch"
                            class="ui-switch"
                            checked={!!props.header.submenu_disabled}
                            disabled={!props.editable}
                            onChange={(e) => props.onHeader({ submenu_disabled: e.currentTarget.checked })}
                            data-ui="header-submenu-disabled"
                        />
                        <span class="ui-label">{t('web.studio.pages.submenu_disabled')}</span>
                    </label>
                    <label class="ui-field inline">
                        <input
                            type="checkbox"
                            role="switch"
                            class="ui-switch"
                            checked={!!props.header.actions_disabled}
                            disabled={!props.editable}
                            onChange={(e) => props.onHeader({ actions_disabled: e.currentTarget.checked })}
                            data-ui="header-actions-disabled"
                        />
                        <span class="ui-label">{t('web.studio.pages.actions_disabled')}</span>
                    </label>
                </div>
            </Show>

            <div class="ui-field">
                <span class="ui-label">{t('web.studio.pages.cover_image')}</span>
                <Show when={props.coverPreviewUrl}>
                    {(src) => (
                        <div class="page-cover">
                            <img src={src()} alt="" />
                        </div>
                    )}
                </Show>
                <Show when={props.editable}>
                    <div class="actions start">
                        <input
                            ref={(el: HTMLInputElement) => (fileInput = el)}
                            class="visually-hidden"
                            type="file"
                            accept="image/png,image/jpeg,image/gif,image/webp"
                            tabindex="-1"
                            aria-hidden="true"
                            onChange={(e) => void onFileChange(e)}
                        />
                        <button
                            ref={(el: HTMLButtonElement) => (pick = el)}
                            type="button"
                            class="button small"
                            aria-disabled={uploading() || !can('media.upload') ? 'true' : undefined}
                            title={can('media.upload') ? undefined : t('problem.permission_denied')}
                            data-ui="header-cover-upload"
                            onClick={() => can('media.upload') && fileInput?.click()}
                        >
                            {t('web.studio.pages.cover_upload')}
                        </button>
                        <Show when={props.coverMediaId}>
                            <button
                                type="button"
                                class="button small"
                                data-ui="header-cover-clear"
                                onClick={() => props.onCover(null, null)}
                            >
                                {t('web.studio.pages.cover_clear')}
                            </button>
                        </Show>
                    </div>
                </Show>
                <Show when={fieldText(props.error, 'cover_media_id')}>
                    {(msg) => <span class="field-error">{msg()}</span>}
                </Show>
                {crop.Dialog()}
            </div>
        </fieldset>
    );
}

export function SectionList(): JSX.Element {
    const sections = load(() => get<SectionDef[]>('/admin/layout/sections'));
    const navigate = useNavigate();
    const [adding, setAdding] = createSignal(false);
    const [local, setLocal] = createSignal<string | null>(null);
    return (
        <Waiting loaded={sections}>
            <div class="stack" data-ui="section-list">
                <div class="toolbar">
                    <p class="muted grow">{t('web.studio.pages.sections_about')}</p>
                    <Show when={may(me(), 'putPageSection')}>
                        <button type="button" class="button primary small" data-ui="section-new" onClick={() => setAdding(true)}>
                            {t('web.studio.pages.section_new')}
                        </button>
                    </Show>
                </div>
                <ul class="rows menu-rows">
                    <For each={sections.data() ?? []}>
                        {(s) => (
                            <li class="row" data-ui="section-row" data-section={s.name}>
                                <a href={`/studio/pages/section/${encodeURIComponent(s.name)}`} data-ui="section-link">
                                    <code>{s.name}</code>
                                </a>
                                <span>{worded(s.title, s.title_key) || <span class="muted">{t('web.studio.pages.untitled')}</span>}</span>
                                <Show when={s.layout}>
                                    {(l) => <span class="chip">{t(`web.studio.pages.layout.${l().layout}`)}</span>}
                                </Show>
                                <Show when={s.submenu}>
                                    {(m) => <span class="chip">{m()}</span>}
                                </Show>
                                <Show when={s.actions_menu}>
                                    {(m) => <span class="chip">{m()}</span>}
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </div>
            <FormDialog
                open={adding()}
                title={t('web.studio.pages.section_new')}
                submit={t('web.studio.menus.open_new')}
                busy={false}
                error={null}
                onSubmit={(form) => {
                    const name = String(form.get('name') ?? '').trim();
                    if (!/^[a-z0-9_]{1,48}$/.test(name)) {
                        setLocal(t('problem.invalid_name'));
                        return focusInvalid('section-new-form');
                    }
                    setAdding(false);
                    navigate(`/studio/pages/section/${name}`);
                }}
                onClose={() => (setAdding(false), setLocal(null))}
                ui="section-new-form"
            >
                <TextField name="name" label={t('web.studio.menus.name')} help={t('web.studio.menus.name_help')} required maxlength={48} error={local()} />
            </FormDialog>
        </Waiting>
    );
}

export function SectionEditor(props: { name: string }): JSX.Element {
    const data = load(() => Promise.all([get<SectionDef[]>('/admin/layout/sections'), get<MenuDef[]>('/admin/layout/menus')]));
    return (
        <Waiting loaded={data}>
            <For each={[data.data()!]}>
                {([sections, menus]) => (
                    <EditSection
                        name={props.name}
                        section={sections.find((s) => s.name === props.name)}
                        menus={menus.filter((m) => m.kind === 'links').map((m) => m.name)}
                    />
                )}
            </For>
        </Waiting>
    );
}

function EditSection(props: { name: string; section: SectionDef | undefined; menus: string[] }): JSX.Element {
    const navigate = useNavigate();
    const initial = (): SectionInput => ({
        title: props.section?.title ?? '',
        title_key: props.section?.title_key ?? null,
        icon: props.section?.icon ?? null,
        submenu: props.section?.submenu ?? null,
        actions_menu: props.section?.actions_menu ?? null,
        cover_media_id: props.section?.cover_media_id ?? null,
        design: props.section?.design ?? emptyHeaderDesign(),
        layout: props.section?.layout ?? null,
    });
    const [draft, setDraft] = createSignal<SectionInput>(initial());
    const [saved, setSaved] = createSignal(JSON.stringify(initial()));
    const [exists, setExists] = createSignal(!!props.section);
    const [coverUrl, setCoverUrl] = createSignal<string | null>(props.section?.cover_image ?? null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [deleting, setDeleting] = createSignal(false);
    const [deleteBusy, setDeleteBusy] = createSignal(false);
    const editable = () => may(me(), 'putPageSection');
    const changed = () => JSON.stringify(draft()) !== saved() || !exists();
    useUnsaved(() => JSON.stringify(draft()) !== saved());

    const update = (patch: Partial<SectionInput>) => setDraft((d) => ({ ...d, ...patch }));
    const save = async () => {
        if (busy()) return;
        setBusy(true);
        setError(null);
        try {
            const res = await send<SectionDef>('PUT', `/admin/layout/sections/${encodeURIComponent(props.name)}`, draft());
            const next: SectionInput = {
                title: res.title,
                title_key: res.title_key,
                icon: res.icon,
                submenu: res.submenu,
                actions_menu: res.actions_menu,
                cover_media_id: res.cover_media_id,
                design: res.design,
                layout: res.layout,
            };
            setDraft(next);
            setSaved(JSON.stringify(next));
            setCoverUrl(res.cover_image ?? null);
            setExists(true);
            notify({ title: t('web.saved'), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    const remove = () => {
        if (deleteBusy()) return;
        setDeleteBusy(true);
        void send('DELETE', `/admin/layout/sections/${encodeURIComponent(props.name)}`)
            .then(() => {
                setSaved(JSON.stringify(draft()));
                setDeleting(false);
                notify({ title: t('web.studio.pages.section_deleted'), kind: 'success' });
                navigate('/studio/pages?tab=sections');
            })
            .catch(setError)
            .finally(() => setDeleteBusy(false));
    };

    return (
        <div class="stack" data-ui="section-editor" data-section={props.name}>
            <p>
                <a href="/studio/pages?tab=sections" data-ui="sections-back">
                    {t('web.studio.pages.section_all')}
                </a>
            </p>
            <section class="card stack" aria-labelledby="section-title">
                <h2 id="section-title" class="card-title">
                    <code>{props.name}</code>
                </h2>
                <div class="field-row">
                    <PlainField label={t('web.studio.pages.title')} value={draft().title ?? ''} readonly={!editable()} error={fieldText(error(), 'title')} onInput={(title) => update({ title })} ui="section-title" />
                    <PlainField label={t('web.studio.pages.title_key')} help={t('web.studio.pages.key_help')} value={draft().title_key ?? ''} readonly={!editable()} error={fieldText(error(), 'title_key')} onInput={(k) => update({ title_key: k.trim() || null })} ui="section-title-key" />
                </div>
                <div class="layout-switch-card" data-ui="section-layout-toggle-card">
                    <div class="layout-switch-copy">
                        <span class="ui-label">{t('web.studio.pages.section_layout_enable')}</span>
                        <span class="muted small">{t('web.studio.pages.section_layout_help')}</span>
                    </div>
                    <InlineSwitch
                        label={t('web.studio.pages.section_layout_enable')}
                        checked={!!draft().layout}
                        disabled={!editable()}
                        ui="section-layout-enabled"
                        onChange={(on) =>
                            update({
                                layout: on
                                    ? {
                                          layout: 'sidebar_left',
                                          width: 'auto',
                                          sticky_columns: true,
                                          side_fallback: 'above',
                                          padding_hidden_on: [],
                                          gap_hidden_on: [],
                                          guest_layout: null,
                                      }
                                    : null,
                            })
                        }
                    />
                </div>
                <Show when={draft().layout}>
                    {(sl) => (
                        <LayoutSelector
                            mode="section"
                            layout={sl().layout ?? 'sidebar_left'}
                            design={{
                                inherit_section_layout: true,
                                width: sl().width ?? 'auto',
                                sticky_columns: sl().sticky_columns ?? true,
                                side_fallback: sl().side_fallback ?? 'above',
                                padding_hidden_on: sl().padding_hidden_on ?? [],
                                gap_hidden_on: sl().gap_hidden_on ?? [],
                                guest_layout: sl().guest_layout ?? null,
                                header: emptyHeaderDesign(),
                            }}
                            editable={editable()}
                            onLayoutChange={(layout) => update({ layout: { ...sl(), layout } })}
                            onDesignChange={(next: PageDesign) => {
                                const updated: SectionLayout = {
                                    layout: sl().layout,
                                    width: next.width ?? 'auto',
                                    sticky_columns: next.sticky_columns ?? true,
                                    side_fallback: next.side_fallback ?? 'above',
                                    padding_hidden_on: next.padding_hidden_on ?? [],
                                    gap_hidden_on: next.gap_hidden_on ?? [],
                                    guest_layout: next.guest_layout ?? null,
                                };
                                update({ layout: updated });
                            }}
                        />
                    )}
                </Show>
                <HeaderSettingsFields
                    mode="section"
                    editable={editable()}
                    menus={props.menus}
                    submenu={draft().submenu ?? null}
                    actionsMenu={draft().actions_menu ?? null}
                    icon={draft().icon ?? null}
                    coverMediaId={draft().cover_media_id ?? null}
                    coverPreviewUrl={coverUrl()}
                    header={draft().design ?? emptyHeaderDesign()}
                    error={error()}
                    prefix="design"
                    onSubmenu={(submenu) => update({ submenu })}
                    onActionsMenu={(actions_menu) => update({ actions_menu })}
                    onIcon={(icon) => update({ icon })}
                    onCover={(cover_media_id, preview) => {
                        update({ cover_media_id });
                        setCoverUrl(preview);
                    }}
                    onHeader={(patch) => update({ design: { ...(draft().design ?? emptyHeaderDesign()), ...patch } })}
                />
            </section>
            <Show when={editable()}>
                <div class="actions start sticky-actions card">
                    <button type="button" class="button primary" data-ui="section-save" aria-disabled={busy() || !changed() ? 'true' : undefined} onClick={() => void save()}>
                        {t('web.save')}
                    </button>
                    <ProblemNote error={error() instanceof Problem && (error() as Problem).errors.length > 0 ? null : error()} ui="section-error" />
                    <Show when={exists() && may(me(), 'deletePageSection')}>
                        <button type="button" class="button grow-start" data-ui="section-delete" onClick={() => setDeleting(true)}>
                            {t('web.studio.pages.section_delete')}
                        </button>
                    </Show>
                </div>
            </Show>
            <FormDialog
                open={deleting()}
                title={t('web.studio.pages.section_delete')}
                submit={t('web.studio.roles.delete')}
                danger
                busy={deleteBusy()}
                error={null}
                onSubmit={remove}
                onClose={() => setDeleting(false)}
                ui="section-delete-form"
            >
                <></>
            </FormDialog>
        </div>
    );
}
