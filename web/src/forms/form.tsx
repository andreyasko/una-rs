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
 *   button. A value una-rs couldn't name the field of (a date left empty, a
 *   number that isn't whole) is said the same way before anything is sent.
 *   Made, the member goes to the item's page.
 * - An edit shows the item's files as they are: only a field whose files
 *   were added to or taken away is sent, whole.
 *
 * A lazy chunk, loaded by a page with the block (member/page.tsx).
 */
import { createSignal, createUniqueId, flush, For, Match, onCleanup, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { backToApp } from '../app/back';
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
import { acceptOf, actionPath, applies, audienceIn, audiencesAt, bodyOf, clearable, describe, enumOf, leavePath, madePath, problemsOf, startValues, statusesFor, targetOf, type Field, type Form, type Place, type Poll } from './model';
import { unfinished } from './unfinished';
import '../social/social.css';
import './forms.css';

/** The field that is an item's cover, in every form that has one (una-rs's `cover_media_id`). */
const COVER = 'cover_media_id';
/** The most uploads a field of several takes (una-rs's `MAX_MEDIA`). */
const MAX_MEDIA = 10;

/** A field's file: one being sent (`file`, with a `preview` of its own to let go of), or one the item has (`file` null). `id` is the upload's, once there is one. */
type Attachment = { key: number; name: string; file: File | null; preview: string | null; progress: number; id: string | null; error: unknown; task: Upload | null };
type Choice = { value: string; label: string };

let made = 0;

/** Lets go of a chosen picture's preview; one of the item's own is an address on the server. */
const release = (a: Attachment) => {
    if (a.file && a.preview) URL.revokeObjectURL(a.preview);
};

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
    // In a group the address names, its members alone until the group says it is public.
    const [values, setValues] = createSignal<Record<string, unknown>>({ ...start, ...(preset.context_id && !editing ? { audience: audienceIn('members') } : {}) });
    const [error, setError] = createSignal<unknown>(null);
    /** Fields edited since una-rs answered: its word on them no longer holds. */
    const [edited, setEdited] = createSignal<ReadonlySet<string>>(new Set());
    const [busy, setBusy] = createSignal(false);
    const [waiting, setWaiting] = createSignal(false);
    const [files, setFiles] = createSignal<Record<string, Attachment[]>>({});
    const [choices, setChoices] = createSignal<Record<string, Choice[]>>({});
    const [roles, setRoles] = createSignal<Schemas['AudienceRole'][]>([]);
    const [groups, setGroups] = createSignal<Schemas['Group'][] | null>(null);
    const editors = new Map<string, EditorHandle>();
    /** What each editor made of the text it started with: read back the same, nobody touched it, and it isn't sent. */
    const untouched = new Map<string, string>();
    let root: HTMLFormElement | undefined;
    let gone = false;
    onCleanup(() => {
        gone = true;
        for (const list of Object.values(files())) for (const a of list) release(a);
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
    /** The group the address names is one the member can't post in: said at once, since una-rs would refuse. */
    const denied = () => {
        const list = groups();
        const id = preset.context_id;
        return !!list && !!id && values().context_id === id && !list.some((g) => g.id === id && g.viewer?.can_post !== false);
    };
    const wrong = (field: Field) => {
        if (field.widget === 'context' && denied()) return t('web.form.group.denied');
        const e = error();
        if (!(e instanceof Problem) || edited().has(field.name)) return null;
        const hit = e.errors.find((x) => targetOf(x.field, shownNames()) === field.name);
        return hit ? fieldText(e, hit.field) : null;
    };
    /** Words for one part of a field that has parts (a poll's question), or null. */
    const wrongPart = (field: Field, part: string) => {
        const e = error();
        return e instanceof Problem && !edited().has(field.name) ? fieldText(e, `${field.name}.${part}`) : null;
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
    const picker = fields.find((f) => f.widget === 'context');
    const audienceField = fields.find((f) => f.name === 'audience');
    /** The group the item is in: chosen here, or, for an edit, the one it was made in (`values.context_id`). */
    const groupId = () => String((picker ? values().context_id : form.values?.context_id) ?? '');
    const place = (): Place => {
        if (!groupId()) return 'none';
        return groups()?.find((g) => g.id === groupId())?.visibility === 'public' ? 'public' : 'members';
    };
    /** What a new item's audience is until the member picks one: the group's in a group, else their own default. */
    let mine = '';
    let picked = false;
    const settleAudience = () => {
        if (editing || !audienceField) return;
        const at = place();
        const now = String(values().audience ?? '');
        if (picked && (now ? audiencesAt(enumOf(audienceField), at).includes(now) : at === 'none')) return;
        picked = false;
        setValues((v) => ({ ...v, audience: at === 'none' ? mine : audienceIn(at) }));
    };
    if (picker || groupId()) {
        void get<Schemas['Group'][]>(picker?.hint?.options ?? '/me/groups').then(
            (list) => {
                if (gone) return;
                setGroups(list);
                flush();
                settleAudience();
            },
            () => {},
        );
    }
    for (const f of fields) {
        if (f.widget === 'select' && f.hint?.options && !enumOf(f).length) {
            void get<{ id: string; name: string }[]>(f.hint.options).then(
                (list) => gone || setChoices((c) => ({ ...c, [f.name]: list.map((x) => ({ value: String(x.id), label: x.name })) })),
                () => {},
            );
        }
    }
    // A new item outside a group starts at the acting profile's default audience (Settings > Privacy), as the composer's does.
    if (!editing && audienceField) {
        void get<Schemas['ContentDefaults']>('/me/content-defaults').then(
            (d) => {
                if (gone || !d.audience) return;
                mine = d.audience;
                settleAudience();
            },
            () => {},
        );
    }
    const loadRoles = () => {
        if (!roles().length) void get<Schemas['AudienceRole'][]>('/content/audience-roles').then((r) => gone || setRoles(r), () => {});
    };
    if (start.audience === 'selected') loadRoles();

    // ---------- Uploads ----------
    const patch = (name: string, key: number, change: Partial<Attachment>) =>
        setFiles((all) => ({ ...all, [name]: (all[name] ?? []).map((a) => (a.key === key ? { ...a, ...change } : a)) }));
    const media = (field: Field) => files()[field.name] ?? [];
    const begin = (field: Field, a: Attachment) => {
        if (!a.file) return;
        const task = upload(a.file, (fraction) => gone || patch(field.name, a.key, { progress: fraction }));
        patch(field.name, a.key, { task, error: null, progress: 0 });
        task.done.then(
            (m) => {
                if (gone) return;
                patch(field.name, a.key, { id: m.id, task: null, progress: 1 });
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
            const a: Attachment = { key: ++made, name: file.name, file, preview: file.type.startsWith('image/') ? URL.createObjectURL(file) : null, progress: 0, id: null, error: null, task: null };
            setFiles((all) => ({ ...all, [field.name]: [...(all[field.name] ?? []), a] }));
            begin(field, a);
        }
    };
    /** Tried again, the button pressed is gone with the error it answered: focus stays on the file, at its Remove. */
    const retry = (field: Field, a: Attachment, button: HTMLElement) => {
        const row = button.closest('li');
        begin(field, a);
        flush();
        row?.querySelector<HTMLElement>('[data-ui="file-remove"]')?.focus();
    };
    // An edit's files, by the ids the form came with; their names and pictures follow.
    if (editing) {
        const present: Record<string, Attachment[]> = {};
        for (const f of fields) {
            if (f.widget !== 'media') continue;
            const ids = [start[f.name]].flat().filter(Boolean) as string[];
            present[f.name] = ids.map((id) => ({ key: ++made, name: t('web.form.media.present'), file: null, preview: null, progress: 1, id, error: null, task: null }));
            for (const a of present[f.name]!) {
                void get<Media>(`/media/${a.id}`).then(
                    (m) => gone || patch(f.name, a.key, { name: m.original_name || a.name, preview: (m.variants.thumb ?? m.variants.poster)?.url ?? (m.kind === 'image' ? m.url : null) }),
                    () => {},
                );
            }
        }
        setFiles(present);
    }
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
        release(a);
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
    /** What an item is once sent: waiting for a moderator, kept as a draft, set for later, or out. */
    const sentWords = (answer: unknown, status: unknown) => {
        const item = (Array.isArray(answer) ? answer[0] : answer) as { moderation?: string } | null;
        if (editing) return t('web.saved');
        if (status === 'draft') return t('web.form.saved_draft');
        if (item?.moderation === 'pending') return t('web.compose.held');
        if (status === 'scheduled') return t('web.form.scheduled');
        return own('done', 'web.form.published');
    };
    /** Focus on the first field refused, which says why under it; else on what is said above the button. */
    const showWrong = () => queueMicrotask(() => (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>('[data-ui="form-error"]'))?.focus());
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
            if (f.widget === 'rich_text') {
                const html = editors.get(f.name)?.value() ?? '';
                now[f.name] = html === untouched.get(f.name) ? start[f.name] : html;
            }
            else if (f.widget === 'media' && files()[f.name]) {
                // What has gone up, in the order it was picked; a field nothing was picked for keeps where it started.
                const ids = media(f).flatMap((a) => (a.id ? [a.id] : []));
                now[f.name] = f.many ? ids : (ids[0] ?? '');
            }
            else if (['text', 'textarea', 'email', 'number', 'date', 'date_time'].includes(f.widget) && data.has(f.name)) now[f.name] = String(data.get(f.name) ?? '');
        }
        setEdited(new Set<string>());
        const found = problemsOf(fields, now, unfinished(root), editing ? start : undefined);
        if (found.length) {
            setError(new Problem(422, 'invalid_input', found));
            return showWrong();
        }
        if (denied()) return showWrong();
        setBusy(true);
        setError(null);
        try {
            const answer = await send<unknown>(form.method === 'PATCH' ? 'PATCH' : form.method === 'PUT' ? 'PUT' : 'POST', actionPath(form.action), bodyOf(fields, now, start, editing));
            notify({ title: sentWords(answer, now.status), kind: 'success' });
            if (props.onSaved) {
                Object.assign(start, now);
                for (const [name, editor] of editors) untouched.set(name, editor.value());
                props.onSaved(answer);
            } else {
                const to = madePath(form.name, answer);
                // Saved, the item takes the form's place in history: Back from it goes where the reader was before the
                // form. An edit opens the item afresh, so the page shows what was saved.
                if (to) navigate(to, { replace: true });
            }
        } catch (err) {
            setError(err);
            showWrong();
        } finally {
            setBusy(false);
        }
    };

    /** Back to where the member came from in the app; opened on its own, the form gives way to what it is about. */
    const cancel = () => {
        const back = backToApp();
        if (back === null) navigate(leavePath(form, editing), { replace: true });
        else history.go(back);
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
                        step={field.widget === 'number' ? (field.prop.type === 'integer' ? '1' : 'any') : undefined}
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
                            handle={(h) => {
                                editors.set(field.name, h);
                                untouched.set(field.name, h.value());
                            }}
                            onInput={() => edit(field.name)}
                            onFiles={attachments && can('media.upload') ? (picked) => attach(attachments, picked) : undefined}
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
                    if (field.widget === 'context') {
                        const mayPost = (groups() ?? []).filter((g) => g.viewer?.can_post !== false).map((g) => ({ value: g.id, label: g.display_name }));
                        return denied() ? [...mayPost, { value: preset.context_id!, label: t('web.form.group.unknown') }] : mayPost;
                    }
                    const listed = choices()[field.name];
                    if (listed) return listed;
                    const offered =
                        field.name === 'audience' ? audiencesAt(enumOf(field), place(), editing ? start.audience : undefined) : field.name === 'status' ? statusesFor(enumOf(field), start.status, editing) : enumOf(field);
                    return offered.map((v) => ({ value: v, label: choiceWords(field, v) }));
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
                                none={clearable(field, editing) && !(field.name === 'audience' && place() !== 'none') ? none : undefined}
                                value={String(values()[field.name] ?? '')}
                                onChange={(v) => {
                                    set(field.name, v);
                                    if (field.name === 'audience') {
                                        picked = true;
                                        if (v === 'selected') loadRoles();
                                    }
                                    // Who can see it goes by the group: one it can't have there gives way to the group's own.
                                    if (field.name === 'context_id') {
                                        flush();
                                        settleAudience();
                                    }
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
                return <MediaField uid={id} field={field} label={w.label} help={w.help} error={wrong(field)} list={media(field)} accept={acceptOf(field)} onPick={(picked) => void choose(field, picked)} onRetry={(a, button) => retry(field, a, button)} onRemove={(a) => drop(field, a)} />;
            case 'poll':
                return <PollField uid={id} label={w.label} value={values()[field.name] as Poll | null} question={wrongPart(field, 'question')} options={wrongPart(field, 'options')} error={wrong(field)} onChange={(p) => set(field.name, p)} />;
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
                        <button type="button" class="button ghost" data-ui="form-cancel" onClick={cancel}>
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
    onRetry: (a: Attachment, button: HTMLElement) => void;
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
                            <li data-ui="form-file" data-state={a().error ? 'failed' : a().id ? 'ready' : 'uploading'}>
                                <Show when={a().preview} fallback={<span class="composer-file-kind" aria-hidden="true" />}>
                                    <img src={a().preview ?? ''} alt="" width="48" height="48" />
                                </Show>
                                <span class="composer-file-name">
                                    <span class="composer-file-title">{a().name}</span>
                                    <Show when={a().task}>
                                        <progress max="100" value={Math.round(a().progress * 100)} aria-label={t('web.compose.uploading', { name: a().name })} />
                                    </Show>
                                    <Show when={a().error}>
                                        <span class="field-error" role="alert" data-ui="file-error">
                                            {problemText(a().error)}
                                        </span>
                                    </Show>
                                </span>
                                <Show when={a().error}>
                                    <button type="button" class="button small" data-ui="file-retry" onClick={(e) => props.onRetry(a(), e.currentTarget)}>
                                        {t('web.retry')}
                                    </button>
                                </Show>
                                <button type="button" class="button ghost icon small" data-ui="file-remove" aria-label={t('web.compose.remove', { name: a().name })} onClick={() => props.onRemove(a())}>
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
function PollField(props: { uid: string; label: string; value: Poll | null; question: string | null; options: string | null; error: string | null; onChange: (poll: Poll | null) => void }): JSX.Element {
    const p = () => props.value;
    const change = (next: Partial<Poll>) => props.onChange({ ...(p() as Poll), ...next });
    // One about neither part is said with the answers, the last thing in the poll.
    const answers = () => props.options ?? (props.question ? null : props.error);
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
                        <input
                            id={`${props.uid}-question`}
                            class="ui-input"
                            data-ui="poll-question"
                            maxlength="300"
                            placeholder={t('web.compose.poll.question')}
                            value={poll().question}
                            aria-invalid={props.question ? 'true' : undefined}
                            aria-describedby={props.question ? `${props.uid}-question-error` : undefined}
                            onInput={(e) => change({ question: e.currentTarget.value })}
                        />
                        <Show when={props.question}>
                            <span class="field-error" id={`${props.uid}-question-error`} data-ui="field-error" data-field="poll.question">
                                {props.question}
                            </span>
                        </Show>
                        {/* By place, not by text: an answer's field stays the same one while it is written. */}
                        <For each={poll().options.map((_, i) => i)}>
                            {(i) => (
                                <div class="form-poll-option">
                                    <input
                                        class="ui-input"
                                        data-ui="poll-option"
                                        maxlength="200"
                                        aria-label={t('web.compose.poll.option', { number: i + 1 })}
                                        placeholder={t('web.compose.poll.option', { number: i + 1 })}
                                        value={poll().options[i] ?? ''}
                                        aria-invalid={answers() && i === 0 ? 'true' : undefined}
                                        aria-describedby={answers() ? `${props.uid}-options-error` : undefined}
                                        onInput={(e) => change({ options: poll().options.map((o, j) => (j === i ? e.currentTarget.value : o)) })}
                                    />
                                    <Show when={poll().options.length > 2}>
                                        <button type="button" class="button ghost icon small" aria-label={t('web.compose.poll.remove_option', { number: i + 1 })} onClick={() => change({ options: poll().options.filter((_, j) => j !== i) })}>
                                            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                                <path d="M18 6 6 18M6 6l12 12" />
                                            </svg>
                                        </button>
                                    </Show>
                                </div>
                            )}
                        </For>
                        <Show when={answers()}>
                            <span class="field-error" id={`${props.uid}-options-error`} data-ui="field-error" data-field="poll">
                                {answers()}
                            </span>
                        </Show>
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
                    </fieldset>
                )}
            </Match>
        </Switch>
    );
}
