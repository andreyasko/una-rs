/**
 * A layout form for a member (`layout.form`, docs/web-member-forms.md): the
 * pages that make a post, a discussion, an event, an album, photos, a video
 * or files draw the form una-rs describes (`GET /forms/{name}`) with no code
 * of their own per form. Its rules are forms/model.ts.
 *
 * - Fields are the `ui/` wrappers over UI SDK (one control each to an
 *   agent), the composer's editor for rich text and its uploads
 *   (compose/upload.ts) for media, each with its progress, Remove and,
 *   when it failed, Try again. A cover is placed in its frame first
 *   (compose/crop.tsx).
 * - Words come from the catalog: `form.<form>.<field>`, then
 *   `form.<module>.<field>`, then `form.<field>`; a choice's under its
 *   field's key with the value after it (AGENTS.md, "Forms are worded in
 *   the catalog").
 * - A submit waits for uploads, sends what was set (`app/send.ts`, with its
 *   Idempotency-Key), and a `422 invalid_input` puts each error under its
 *   field, focus on the first; one no shown field has is said above the
 *   button. Made, the member goes to the item's page.
 *
 * A lazy chunk, loaded by a page with the block (member/page.tsx).
 */
import { createSignal, createUniqueId, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { navigate, useSearchParams } from '../app/router';
import { send } from '../app/send';
import { Editor, type EditorHandle } from '../compose/editor';
import { coverCrop } from '../compose/crop';
import { upload, type Media, type Upload } from '../compose/upload';
import { DATE_WORDS } from '../app/control-words';
import { can } from '../app/session';
import { ChoiceSelect, DateControl, TextControl } from '../ui/form-controls';
import { SwitchField } from '../ui/switch';
import { acceptOf, actionPath, applies, audiencesFor, bodyOf, clearable, describe, enumOf, madePath, startValues, targetOf, type Field, type Form, type Poll } from './model';
import '../social/social.css';
import './forms.css';

/** The field that is an item's cover, in every form that has one (una-rs's `cover_media_id`). */
const COVER = 'cover_media_id';
/** The most uploads a field of several takes (una-rs's `MAX_MEDIA`). */
const MAX_MEDIA = 10;

type Attachment = { key: number; file: File; preview: string | null; progress: number; media: Media | null; error: unknown; task: Upload | null };
type Choice = { value: string; label: string };

let made = 0;

/** The catalog keys a field's words may be under, the form's own first. */
function keysOf(form: string, field: Field): string[] {
    if (field.hint?.label_key) return [field.hint.label_key];
    const module = form.split('.')[0];
    return [`form.${form}.${field.name}`, `form.${module}.${field.name}`, `form.${field.name}`];
}

/**
 * `onSaved`: the form stays where it is after a save and hands the answer over (a group's Settings keeps it), in
 * place of opening the item; what was saved becomes what the next save compares with.
 */
export function LayoutForm(props: { form: Form; heading?: string; onSaved?: (answer: unknown) => void }): JSX.Element {
    const form = props.form;
    const uid = createUniqueId();
    const [params] = useSearchParams();
    const fields = describe(form);
    const editing = form.method === 'PATCH' || !!form.values;
    const preset: Record<string, string> = {};
    if (params.context_id && fields.some((f) => f.name === 'context_id')) preset.context_id = params.context_id;
    const start = startValues(fields, form, preset);
    const [values, setValues] = createSignal<Record<string, unknown>>({ ...start });
    const [error, setError] = createSignal<unknown>(null);
    /** Fields edited since una-rs answered: its word on them no longer holds. */
    const [edited, setEdited] = createSignal<ReadonlySet<string>>(new Set());
    const [busy, setBusy] = createSignal(false);
    const [waiting, setWaiting] = createSignal(false);
    const [files, setFiles] = createSignal<Record<string, Attachment[]>>({});
    const [choices, setChoices] = createSignal<Record<string, Choice[]>>({});
    const [roles, setRoles] = createSignal<Schemas['AudienceRole'][]>([]);
    const editors = new Map<string, EditorHandle>();
    let root: HTMLFormElement | undefined;
    let gone = false;
    onCleanup(() => {
        gone = true;
        for (const list of Object.values(files())) for (const a of list) if (a.preview) URL.revokeObjectURL(a.preview);
    });

    const set = (name: string, value: unknown) => {
        setValues((v) => ({ ...v, [name]: value }));
        edit(name);
    };
    const edit = (name: string) => {
        if (error() && !edited().has(name)) setEdited((s) => new Set([...s, name]));
    };
    const words = (field: Field) => {
        const keys = keysOf(form.name, field);
        const label = keys.find(has);
        const help = keys.map((k) => `${k}.help`).find(has);
        return { label: label ? t(label) : field.name, help: help ? t(help) : null };
    };
    const choiceWords = (field: Field, value: string) => {
        const named = field.hint?.choices?.find((c) => c.value === value);
        if (named) return has(named.label_key) ? t(named.label_key) : value;
        const key = keysOf(form.name, field)
            .map((k) => `${k}.${value}`)
            .find(has);
        return key ? t(key) : value;
    };
    const shownNames = () => fields.filter((f) => applies(f, values())).map((f) => f.name);
    const wrong = (field: Field) => {
        const e = error();
        if (!(e instanceof Problem) || edited().has(field.name)) return null;
        const hit = e.errors.find((x) => targetOf(x.field, shownNames()) === field.name);
        return hit ? fieldText(e, hit.field) : null;
    };
    /** Words for what una-rs refused that no shown field says. */
    const other = () => {
        const e = error();
        if (!e) return '';
        if (e instanceof Problem && e.errors.length) {
            const lost = e.errors.filter((x) => !targetOf(x.field, shownNames()));
            return lost.map((x) => fieldText(e, x.field)).filter(Boolean).join(' ');
        }
        return problemText(e);
    };

    // ---------- Choices that come from the API ----------
    for (const f of fields) {
        if (f.widget === 'context') {
            void get<Schemas['Group'][]>(f.hint?.options ?? '/me/groups').then(
                (groups) => gone || setChoices((c) => ({ ...c, [f.name]: groups.filter((g) => g.viewer?.can_post !== false).map((g) => ({ value: g.id, label: g.display_name })) })),
                () => {},
            );
        } else if (f.widget === 'select' && f.hint?.options && !enumOf(f).length) {
            void get<{ id: string; name: string }[]>(f.hint.options).then(
                (list) => gone || setChoices((c) => ({ ...c, [f.name]: list.map((x) => ({ value: String(x.id), label: x.name })) })),
                () => {},
            );
        }
    }
    // A new item outside a group starts at the acting profile's default audience (Settings > Privacy), as the composer's does.
    if (!editing && fields.some((f) => f.name === 'audience') && !preset.context_id) {
        void get<Schemas['ContentDefaults']>('/me/content-defaults').then(
            (d) => {
                if (gone || !d.audience || values().audience) return;
                start.audience = d.audience;
                setValues((v) => ({ ...v, audience: d.audience }));
            },
            () => {},
        );
    }
    const loadRoles = () => {
        if (!roles().length) void get<Schemas['AudienceRole'][]>('/content/audience-roles').then((r) => gone || setRoles(r), () => {});
    };

    // ---------- Uploads ----------
    const patch = (name: string, key: number, change: Partial<Attachment>) =>
        setFiles((all) => ({ ...all, [name]: (all[name] ?? []).map((a) => (a.key === key ? { ...a, ...change } : a)) }));
    const media = (field: Field) => files()[field.name] ?? [];
    const begin = (field: Field, a: Attachment) => {
        const task = upload(a.file, (fraction) => gone || patch(field.name, a.key, { progress: fraction }));
        patch(field.name, a.key, { task, error: null, progress: 0 });
        task.done.then(
            (m) => {
                if (gone) return;
                patch(field.name, a.key, { media: m, task: null, progress: 1 });
            },
            (e) => gone || patch(field.name, a.key, { error: e, task: null }),
        );
    };
    const attach = (field: Field, picked: File[]) => {
        edit(field.name);
        const room = (field.many ? MAX_MEDIA : 1) - (field.many ? media(field).length : 0);
        if (!field.many) for (const a of media(field)) drop(field, a, false);
        if (picked.length > room) notify({ title: t('web.compose.attach.limit', { count: MAX_MEDIA }), kind: 'error' });
        for (const file of picked.slice(0, Math.max(0, room))) {
            const a: Attachment = { key: ++made, file, preview: file.type.startsWith('image/') ? URL.createObjectURL(file) : null, progress: 0, media: null, error: null, task: null };
            setFiles((all) => ({ ...all, [field.name]: [...(all[field.name] ?? []), a] }));
            begin(field, a);
        }
    };
    const crop = coverCrop();
    /** Covers chosen and not placed yet: sent now, the form would go without them. */
    const [placing, setPlacing] = createSignal(0);
    /** Files chosen for a field. A cover replaces the one there only once it is placed: given up, that one stays. */
    const choose = async (field: Field, picked: File[]) => {
        if (field.name !== COVER || !picked[0]) return attach(field, picked);
        setPlacing((n) => n + 1);
        const cover = await crop.ask(picked[0], root?.querySelector<HTMLElement>(`[data-ui="form-media-pick"][data-field="${field.name}"]`));
        if (gone) return;
        setPlacing((n) => n - 1);
        if (cover) attach(field, [cover]);
    };
    const drop = (field: Field, a: Attachment, focus = true) => {
        a.task?.abort();
        if (a.preview) URL.revokeObjectURL(a.preview);
        setFiles((all) => ({ ...all, [field.name]: (all[field.name] ?? []).filter((x) => x.key !== a.key) }));
        if (focus) queueMicrotask(() => root?.querySelector<HTMLElement>(`[data-ui="form-media-pick"][data-field="${field.name}"]`)?.focus());
    };
    const all = () => Object.values(files()).flat();
    const uploading = () => placing() > 0 || all().some((a) => a.task);
    const failed = () => all().some((a) => a.error);
    /** Where files dropped or pasted in the editor go: the form's field of several uploads. */
    const attachments = fields.find((f) => f.widget === 'media' && f.many) ?? null;

    // ---------- Submit ----------
    // A form that doesn't publish an item (a group) words its button and its notice itself: `form.<form>.submit` and `.done`.
    const own = (part: 'submit' | 'done', fallback: string) => (has(`form.${form.name}.${part}`) ? t(`form.${form.name}.${part}`) : t(fallback));
    const submit = async (e?: SubmitEvent) => {
        e?.preventDefault();
        if (busy() || !root) return;
        if (uploading()) return void setWaiting(true);
        setWaiting(false);
        if (failed()) return void root.querySelector<HTMLElement>('[data-ui="file-retry"]')?.focus();
        // What the plain fields hold, as typed: they aren't followed key by key.
        const data = new FormData(root);
        const now: Record<string, unknown> = { ...values() };
        for (const f of fields) {
            if (f.widget === 'rich_text') now[f.name] = editors.get(f.name)?.value() ?? '';
            else if (f.widget === 'media' && files()[f.name]) {
                // What has gone up, in the order it was picked; a field nothing was picked for keeps where it started.
                const ids = media(f).flatMap((a) => (a.media ? [a.media.id] : []));
                now[f.name] = f.many ? ids : (ids[0] ?? '');
            }
            else if (['text', 'textarea', 'email', 'number', 'date', 'date_time'].includes(f.widget) && data.has(f.name)) now[f.name] = String(data.get(f.name) ?? '');
        }
        setBusy(true);
        setError(null);
        setEdited(new Set<string>());
        try {
            const answer = await send<unknown>(form.method === 'PATCH' ? 'PATCH' : form.method === 'PUT' ? 'PUT' : 'POST', actionPath(form.action), bodyOf(fields, now, start, editing));
            notify({ title: editing ? t('web.saved') : own('done', 'web.form.published'), kind: 'success' });
            if (props.onSaved) {
                Object.assign(start, now);
                props.onSaved(answer);
            } else {
                const to = madePath(form.name, answer);
                // Saved, the item takes the form's place in history: Back from it goes where the reader was before the
                // form. An edit opens the item afresh, so the page shows what was saved.
                if (to) navigate(to, { replace: true });
            }
        } catch (err) {
            setError(err);
            // Focus on the first field una-rs refused, which says why under it; else on what it said above the button.
            queueMicrotask(() => (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>('[data-ui="form-error"]'))?.focus());
        } finally {
            setBusy(false);
        }
    };

    // ---------- Fields ----------
    const fieldView = (field: Field): JSX.Element => {
        const w = words(field);
        const id = `${uid}-${field.name}`;
        const errorId = `${id}-error`;
        const helpId = `${id}-help`;
        const described = () => [w.help ? helpId : '', wrong(field) ? errorId : ''].filter(Boolean).join(' ') || undefined;
        const invalid = () => (wrong(field) ? 'true' : undefined);
        // A plain value, not an expression: written into the element once. Read in the JSX, it would be written again
        // whenever the element's other attributes change (an error coming or going), undoing what was typed.
        const initial = String(start[field.name] ?? '');
        const aria = {
            get 'aria-describedby'() {
                return described();
            },
            get 'aria-invalid'() {
                return invalid();
            },
        };
        const notes = (
            <>
                <Show when={w.help}>
                    <span class="muted small" id={helpId}>
                        {w.help}
                    </span>
                </Show>
                <Show when={wrong(field)}>
                    {(m) => (
                        <span class="field-error" id={errorId} data-ui="field-error" data-field={field.name}>
                            {m()}
                        </span>
                    )}
                </Show>
            </>
        );
        const label = (
            <label class="ui-label" for={id}>
                {w.label}
            </label>
        );
        switch (field.widget) {
            case 'text':
            case 'email':
            case 'number':
                return (
                    <TextControl
                        id={id}
                        name={field.name}
                        label={w.label}
                        help={w.help}
                        required={field.required}
                        type={field.widget === 'text' ? (field.name.endsWith('_url') ? 'url' : 'text') : field.widget}
                        step={field.widget === 'number' ? '1' : undefined}
                        maxLength={field.prop.maxLength}
                        initial={String(start[field.name] ?? '')}
                        error={wrong(field)}
                        onEdit={() => edit(field.name)}
                        ui={`form-field-${field.name}`}
                    />
                );
            case 'textarea':
                return (
                    <div class="ui-field" data-ui={`form-field-${field.name}`}>
                        {label}
                        <textarea class="ui-input" id={id} name={field.name} rows="3" maxlength={field.prop.maxLength} required={field.required} aria-describedby={described()} aria-invalid={invalid()} value={initial} onInput={() => edit(field.name)} />
                        {notes}
                    </div>
                );
            case 'rich_text':
                return (
                    <div class="ui-field" data-ui={`form-field-${field.name}`}>
                        <span class="ui-label" id={`${id}-label`}>
                            {w.label}
                        </span>
                        <Editor
                            label={w.label}
                            initial={String(start[field.name] ?? '')}
                            invalid={!!wrong(field)}
                            describedBy={described()}
                            handle={(h) => editors.set(field.name, h)}
                            onInput={() => edit(field.name)}
                            onFiles={attachments ? (picked) => attach(attachments, picked) : undefined}
                            onSubmit={() => void submit()}
                        />
                        {notes}
                    </div>
                );
            case 'date':
                return (
                    <DateControl
                        id={id}
                        name={field.name}
                        label={w.label}
                        help={w.help}
                        required={field.required}
                        locale={document.documentElement.lang || undefined}
                        initial={String(start[field.name] ?? '') || undefined}
                        error={wrong(field)}
                        onEdit={() => edit(field.name)}
                        words={DATE_WORDS()}
                        ui={`form-field-${field.name}`}
                    />
                );
            case 'date_time':
                return (
                    <div class="ui-field" data-ui={`form-field-${field.name}`}>
                        {label}
                        <input class="ui-input" type="datetime-local" id={id} name={field.name} required={field.required} value={initial} aria-describedby={described()} aria-invalid={invalid()} onInput={() => edit(field.name)} />
                        {notes}
                    </div>
                );
            case 'toggle':
                return (
                    <div class="form-toggle" data-ui={`form-field-${field.name}`}>
                        <SwitchField label={w.label} description={w.help ?? undefined} checked={!!values()[field.name]} onCheckedChange={(on) => set(field.name, on)} />
                        {notes}
                    </div>
                );
            case 'select':
            case 'radio':
            case 'context': {
                const list = (): Choice[] => {
                    if (field.name === 'audience') return audiencesFor(field, !!values().context_id).map((v) => ({ value: v, label: choiceWords(field, v) }));
                    const listed = choices()[field.name];
                    if (listed) return listed;
                    return enumOf(field).map((v) => ({ value: v, label: choiceWords(field, v) }));
                };
                const none = field.widget === 'context' ? t('web.form.no_group') : field.name === 'audience' ? t('web.form.default') : t('web.form.none');
                return (
                    // No group the viewer may post in: nothing to choose.
                    <Show when={field.widget !== 'context' || list().length}>
                        <div class="ui-field" data-ui={`form-field-${field.name}`}>
                            {label}
                            <ChoiceSelect
                                id={id}
                                name={field.name}
                                required={field.required && !field.nullable}
                                choices={list()}
                                placeholder={none}
                                none={clearable(field) ? none : undefined}
                                value={String(values()[field.name] ?? '')}
                                onChange={(v) => {
                                    set(field.name, v);
                                    if (field.name === 'audience' && v === 'selected') loadRoles();
                                    // A group's members are an audience only in a group.
                                    if (field.name === 'context_id' && !v && values().audience === 'context') set('audience', '');
                                }}
                                aria={aria}
                            />
                            {notes}
                            <Show when={field.name === 'audience' && values().audience === 'selected'}>
                                <fieldset class="form-roles" data-ui="form-roles">
                                    <legend class="ui-label">{t('web.compose.roles')}</legend>
                                    <For each={roles()}>
                                        {(role) => (
                                            <label class="composer-check">
                                                <input
                                                    type="checkbox"
                                                    checked={(values().selected_roles as string[]).includes(role.key)}
                                                    onChange={(e) => {
                                                        const now = values().selected_roles as string[];
                                                        set('selected_roles', e.currentTarget.checked ? [...now, role.key] : now.filter((r) => r !== role.key));
                                                        // The roles' errors are said under the audience (targetOf).
                                                        edit('audience');
                                                    }}
                                                />
                                                <span>{role.title}</span>
                                            </label>
                                        )}
                                    </For>
                                </fieldset>
                            </Show>
                        </div>
                    </Show>
                );
            }
            case 'media':
                return <MediaField uid={id} field={field} label={w.label} help={w.help} error={wrong(field)} list={media(field)} accept={acceptOf(field)} onPick={(picked) => void choose(field, picked)} onRetry={(a) => begin(field, a)} onRemove={(a) => drop(field, a)} />;
            case 'poll':
                return <PollField uid={id} label={w.label} value={values()[field.name] as Poll | null} error={wrong(field)} onChange={(p) => set(field.name, p)} />;
        }
        return null;
    };

    return (
        <section class="layout-form block" data-ui="layout-form" data-form={form.name} aria-labelledby={props.heading ? `${uid}-title` : undefined}>
            <Show when={props.heading}>
                <h1 id={`${uid}-title`} class="layout-form-title">
                    {props.heading}
                </h1>
            </Show>
            <Show
                when={form.allowed}
                fallback={
                    <p class="muted" data-ui="form-denied">
                        {t('problem.permission_denied')}
                    </p>
                }
            >
                <form class="layout-form-body" data-ui="layout-form-body" ref={(el: HTMLFormElement) => (root = el)} onSubmit={(e) => void submit(e)} novalidate>
                    <For each={fields}>{(f) => <Show when={applies(f, values())}>{fieldView(f)}</Show>}</For>
                    <Show when={waiting() && uploading()}>
                        <p class="muted small" role="status" data-ui="form-waiting">
                            {t('web.form.wait_uploads')}
                        </p>
                    </Show>
                    <Show when={other()}>
                        {(m) => (
                            <p class="form-error" role="alert" tabindex="-1" data-ui="form-error">
                                {m()}
                            </p>
                        )}
                    </Show>
                    <div class="actions start">
                        <button type="submit" class="button primary" data-ui="form-submit" aria-disabled={busy() ? 'true' : undefined} aria-busy={busy() ? 'true' : undefined}>
                            {editing ? t('web.save') : own('submit', 'web.form.publish')}
                        </button>
                        <button type="button" class="button ghost" data-ui="form-cancel" onClick={() => history.back()}>
                            {t('web.cancel')}
                        </button>
                    </div>
                </form>
            </Show>
            {crop.Dialog()}
        </section>
    );
}

/** Uploads for a field: picked, each going up with its progress, removable, and tried again when it failed. */
function MediaField(props: {
    uid: string;
    field: Field;
    label: string;
    help: string | null;
    error: string | null;
    list: Attachment[];
    accept?: string;
    onPick: (files: File[]) => void;
    onRetry: (a: Attachment) => void;
    onRemove: (a: Attachment) => void;
}): JSX.Element {
    let picker: HTMLInputElement | undefined;
    const name = props.field.name;
    const full = () => props.field.many && props.list.length >= MAX_MEDIA;
    const noUpload = () => (can('media.upload') ? undefined : t('problem.permission_denied'));
    return (
        <fieldset class="ui-field form-media" data-ui={`form-field-${name}`}>
            <legend class="ui-label">
                {props.label}
            </legend>
            <Show when={props.list.length}>
                <ul class="composer-files form-files" data-ui="form-files">
                    <For each={props.list} keyed={(a) => a.key}>
                        {(a) => (
                            <li data-ui="form-file" data-state={a().error ? 'failed' : a().media ? 'ready' : 'uploading'}>
                                <Show when={a().preview} fallback={<span class="composer-file-kind" aria-hidden="true" />}>
                                    <img src={a().preview ?? ''} alt="" width="48" height="48" />
                                </Show>
                                <span class="composer-file-name">
                                    <span class="composer-file-title">{a().file.name}</span>
                                    <Show when={a().task}>
                                        <progress max="100" value={Math.round(a().progress * 100)} aria-label={t('web.compose.uploading', { name: a().file.name })} />
                                    </Show>
                                    <Show when={a().error}>
                                        <span class="field-error" role="alert" data-ui="file-error">
                                            {problemText(a().error)}
                                        </span>
                                    </Show>
                                </span>
                                <Show when={a().error}>
                                    <button type="button" class="button small" data-ui="file-retry" onClick={() => props.onRetry(a())}>
                                        {t('web.retry')}
                                    </button>
                                </Show>
                                <button type="button" class="button ghost icon small" data-ui="file-remove" aria-label={t('web.compose.remove', { name: a().file.name })} onClick={() => props.onRemove(a())}>
                                    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                        <path d="M18 6 6 18M6 6l12 12" />
                                    </svg>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
            <input
                ref={(el: HTMLInputElement) => (picker = el)}
                type="file"
                class="ui-input"
                hidden
                multiple={props.field.many}
                accept={props.accept}
                data-ui="form-media-input"
                data-field={name}
                onChange={(e) => {
                    props.onPick(Array.from(e.currentTarget.files ?? []));
                    e.currentTarget.value = '';
                }}
            />
            <div class="actions start">
                <button type="button" class="button small" data-ui="form-media-pick" data-field={name} aria-disabled={full() || noUpload() ? 'true' : undefined} title={noUpload()} aria-invalid={props.error ? 'true' : undefined} aria-describedby={props.error ? `${props.uid}-error` : undefined} onClick={() => full() || noUpload() || picker?.click()}>
                    {props.field.many ? t('web.form.media.choose_many') : props.list.length ? t('web.form.media.replace') : t('web.form.media.choose')}
                </button>
            </div>
            <Show when={props.help}>
                <span class="muted small">{props.help}</span>
            </Show>
            <Show when={props.error}>
                <span class="field-error" id={`${props.uid}-error`} data-ui="field-error" data-field={name}>
                    {props.error}
                </span>
            </Show>
        </fieldset>
    );
}

/** A poll to put on the item: off until added, then a question and two to ten answers. */
function PollField(props: { uid: string; label: string; value: Poll | null; error: string | null; onChange: (poll: Poll | null) => void }): JSX.Element {
    const p = () => props.value;
    const change = (next: Partial<Poll>) => props.onChange({ ...(p() as Poll), ...next });
    return (
        <Switch>
            <Match when={!p()}>
                <div class="ui-field" data-ui="form-field-poll">
                    <div class="actions start">
                        <button type="button" class="button small" data-ui="form-poll-add" onClick={() => props.onChange({ question: '', options: ['', ''], hidden_results: false })}>
                            {t('web.form.poll.add')}
                        </button>
                    </div>
                </div>
            </Match>
            <Match when={p()}>
                {(poll) => (
                    <fieldset class="ui-field composer-poll form-poll" data-ui="form-field-poll">
                        <legend class="ui-label">{props.label}</legend>
                        <label class="visually-hidden" for={`${props.uid}-question`}>
                            {t('web.compose.poll.question')}
                        </label>
                        <input id={`${props.uid}-question`} class="ui-input" data-ui="poll-question" maxlength="300" placeholder={t('web.compose.poll.question')} value={poll().question} onInput={(e) => change({ question: e.currentTarget.value })} />
                        <For each={poll().options}>
                            {(option, i) => (
                                <div class="form-poll-option">
                                    <input class="ui-input" data-ui="poll-option" maxlength="200" aria-label={t('web.compose.poll.option', { number: i() + 1 })} placeholder={t('web.compose.poll.option', { number: i() + 1 })} value={option} onInput={(e) => change({ options: poll().options.map((o, j) => (j === i() ? e.currentTarget.value : o)) })} />
                                    <Show when={poll().options.length > 2}>
                                        <button type="button" class="button ghost icon small" aria-label={t('web.compose.poll.remove_option', { number: i() + 1 })} onClick={() => change({ options: poll().options.filter((_, j) => j !== i()) })}>
                                            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                                <path d="M18 6 6 18M6 6l12 12" />
                                            </svg>
                                        </button>
                                    </Show>
                                </div>
                            )}
                        </For>
                        <label class="composer-check">
                            <input type="checkbox" checked={poll().hidden_results} onChange={(e) => change({ hidden_results: e.currentTarget.checked })} />
                            <span>{t('web.compose.poll.hidden')}</span>
                        </label>
                        <div class="actions start">
                            <Show when={poll().options.length < 10}>
                                <button type="button" class="button small" data-ui="poll-add" onClick={() => change({ options: [...poll().options, ''] })}>
                                    {t('web.compose.poll.add_option')}
                                </button>
                            </Show>
                            <button type="button" class="button small ghost" data-ui="form-poll-remove" onClick={() => props.onChange(null)}>
                                {t('web.form.poll.remove')}
                            </button>
                        </div>
                        <Show when={props.error}>
                            <span class="field-error" data-ui="field-error" data-field="poll">
                                {props.error}
                            </span>
                        </Show>
                    </fieldset>
                )}
            </Match>
        </Switch>
    );
}
