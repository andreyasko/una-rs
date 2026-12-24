/**
 * Editing a profile in its own header (docs/web-member-profiles.md, "Editing
 * in place"): the form is `GET /forms/identity.profile?id=…`, one request
 * with its fields, their words, their choices and the current values, the
 * site's own fields among them; saved with `PATCH /profiles/{id}`, which is
 * sent only what changed (logic.ts, `editBody`). Every refusal is worded
 * from the catalog at its field, or above the buttons.
 *
 * The picture and the cover are changed at once, not with Save, as NEO does:
 * an upload (compose/upload.ts) made the profile's with `PUT
 * /profiles/{id}/avatar|cover`, or taken off with `DELETE`; the header
 * shows each as una-rs answered it.
 *
 * A lazy chunk, loaded when Edit profile is pressed.
 */
import { createSignal, createUniqueId, For, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { can, loadMe } from '../app/session';
import { DATE_WORDS } from '../app/control-words';
import { upload } from '../compose/upload';
import { fieldWords, refusalWords } from '../social/words';
import { ChoiceSelect, DateControl } from '../ui/form-controls';
import * as api from './api';
import { current, editBody, errorField, ownChoices, richToText, type EditHint } from './logic';
import './profiles.css';
import { Wait } from '../ui/wait';

type Form = api.Form & { fields: EditHint[] };

/** The catalog keys a field's label may be under: the site's own, else the form's, the module's, then every form's. */
function labelOf(hint: EditHint): string {
    const keys = hint.label_key ? [hint.label_key] : [`form.identity.profile.${hint.field}`, `form.identity.${hint.field}`, `form.${hint.field}`];
    const key = keys.find(has);
    return key ? t(key) : hint.field.replace(/^fields\./, '');
}
function helpOf(hint: EditHint): string | null {
    const keys = hint.label_key ? [`${hint.label_key}.help`] : [`form.identity.profile.${hint.field}.help`, `form.identity.${hint.field}.help`];
    const key = keys.find(has);
    return key ? t(key) : null;
}
/** A choice's words: the list's, for the site's fields; the form's own for the profile's audiences. */
const choiceWords = (field: string, value: string) => {
    const key = [`form.identity.${field}.${value}`, `form.audience.${value}`].find(has);
    return key ? t(key) : value;
};

/** A datetime as `<input type="datetime-local">` holds it, in the browser's time. */
function localTime(at: string): string {
    const d = new Date(at);
    if (Number.isNaN(d.getTime())) return '';
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

const SHOWN = new Set(['text', 'textarea', 'rich_text', 'number', 'toggle', 'date', 'date_time', 'select', 'radio', 'multi_select', 'checkboxes', 'range']);

export function ProfileEditor(props: { profile: api.Profile; onClose: (saved: boolean) => void; onProfile: (p: api.Profile) => void }): JSX.Element {
    const [form, setForm] = createSignal<Form | null>(null);
    const [failed, setFailed] = createSignal<unknown>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [profile, setProfile] = createSignal(props.profile);
    const [pictures, setPictures] = createSignal(false);
    let root: HTMLFormElement | undefined;
    let gone = false;
    onCleanup(() => (gone = true));
    const heading = createUniqueId();

    const load = () => {
        setFailed(null);
        api.editForm(props.profile.id).then(
            (f) => {
                if (gone) return;
                setForm(f as Form);
                queueMicrotask(() => root?.querySelector<HTMLElement>('[data-ui="profile-field"] :is(input, textarea, select)')?.focus());
            },
            (e: unknown) => gone || setFailed(e),
        );
    };
    load();

    const hints = () => (form()?.fields ?? []).filter((h) => SHOWN.has(h.widget));
    const values = () => (form()?.values ?? {}) as Record<string, unknown>;

    const save = async (e: SubmitEvent) => {
        e.preventDefault();
        const f = form();
        if (!f || busy() || !root) return;
        const body = editBody(hints(), values(), new FormData(root));
        if (!Object.keys(body).length) {
            props.onClose(pictures());
            return;
        }
        setBusy(true);
        setError(null);
        try {
            props.onProfile(await api.update(props.profile.id, body));
            notify({ title: t('web.profile.edit.saved'), kind: 'success' });
            // The account menu and the profile switch show the name and the picture too.
            void loadMe().catch(() => {});
            props.onClose(true);
        } catch (err) {
            if (gone) return;
            setError(err);
            // Focus goes to the first field una-rs refused, or the words above the buttons.
            queueMicrotask(() => (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>('[data-ui="profile-edit-error"]'))?.focus());
        } finally {
            if (!gone) setBusy(false);
        }
    };

    const picked = (p: api.Profile) => {
        setPictures(true);
        setProfile(p);
        props.onProfile(p);
        void loadMe().catch(() => {});
    };

    const shownFields = () => hints().map(errorField);

    return (
        <form class="profile-editor" data-ui="profile-editor" aria-labelledby={heading} ref={(el: HTMLFormElement) => (root = el)} onSubmit={(e) => void save(e)} novalidate>
            <h1 id={heading} class="profile-editor-title">
                {t('web.profile.edit.title')}
            </h1>
            <Pictures profile={profile()} onProfile={picked} />
            <Show
                when={form()}
                fallback={
                    <Show when={failed()} fallback={<Wait class="profile-editing" />}>
                        <p class="form-error" role="alert">
                            {refusalWords(failed())}
                        </p>
                        <div class="actions start">
                            <button type="button" class="button" onClick={load}>
                                {t('web.retry')}
                            </button>
                        </div>
                    </Show>
                }
            >
                <For each={hints()}>{(hint) => <Field hint={hint} schema={form()!.schema} value={current(hint, values())} audience={values()[`${hint.field}.audience`] as string | undefined} error={error()} />}</For>
            </Show>
            <Show when={error() && refusalWords(error(), ...shownFields())}>
                {(words) => (
                    <p class="form-error" role="alert" tabindex="-1" data-ui="profile-edit-error">
                        {words()}
                    </p>
                )}
            </Show>
            <div class="actions">
                <button type="button" class="button" data-ui="profile-edit-cancel" onClick={() => props.onClose(pictures())}>
                    {pictures() ? t('web.profile.edit.done') : t('web.cancel')}
                </button>
                <button type="submit" class="button primary" data-ui="profile-edit-save" aria-disabled={busy() || !form() ? 'true' : undefined}>
                    {busy() ? t('web.profile.edit.saving') : t('web.profile.edit.save')}
                </button>
            </div>
        </form>
    );
}

/** One field of the form, drawn by its widget, with its words, its help line and una-rs's refusal of it. */
function Field(props: { hint: EditHint; schema: unknown; value: unknown; audience?: string; error: unknown }): JSX.Element {
    const id = createUniqueId();
    const h = props.hint;
    const name = h.field;
    const problem = () => fieldWords(props.error, errorField(h));
    const help = helpOf(h);
    const described = () => [help ? `${id}-help` : '', problem() ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined;
    const invalid = () => (problem() ? 'true' : undefined);
    // Getters, so a problem coming or going changes a select's attributes without making it again.
    const aria = {
        get 'aria-describedby'() {
            return described();
        },
        get 'aria-invalid'() {
            return invalid();
        },
    };
    const text = (v: unknown) => (typeof v === 'string' ? v : typeof v === 'number' ? String(v) : '');
    const choices = (): { value: string; words: string }[] =>
        h.choices?.length ? h.choices.map((c) => ({ value: c.value, words: has(c.label_key) ? t(c.label_key) : c.value })) : ownChoices(props.schema, name).map((v) => ({ value: v, words: choiceWords(name, v) }));
    const chosen = (v: string) => (Array.isArray(props.value) ? props.value.map(String).includes(v) : text(props.value) === v);
    const group = h.widget === 'radio' || h.widget === 'multi_select' || h.widget === 'checkboxes' || h.widget === 'range';

    const control = (): JSX.Element => {
        switch (h.widget) {
            case 'textarea':
            case 'rich_text':
                return <textarea class="ui-input" id={id} name={name} rows="4" aria-invalid={invalid()} aria-describedby={described()} ref={(el: HTMLTextAreaElement) => (el.value = h.widget === 'rich_text' ? richToText(text(props.value)) : text(props.value))} />;
            case 'number':
                return <input class="ui-input" id={id} name={name} type="number" step="any" inputmode="decimal" aria-invalid={invalid()} aria-describedby={described()} ref={(el: HTMLInputElement) => (el.value = text(props.value))} />;
            case 'date':
                // A date field draws its own label, help line and refusal (see below), as the sign-up's does.
                return (
                    <DateControl
                        id={id}
                        name={name}
                        ui="profile-date"
                        label={labelOf(h)}
                        help={help}
                        error={problem()}
                        locale={document.documentElement.lang || undefined}
                        min="1900-01-01"
                        max={`${new Date().getFullYear() + 10}-12-31`}
                        initial={text(props.value) || undefined}
                        problems={{ badInput: t('problem.invalid'), rangeUnderflow: t('problem.invalid'), rangeOverflow: t('problem.invalid') }}
                        words={DATE_WORDS()}
                    />
                );
            case 'date_time':
                return <input class="ui-input" id={id} name={name} type="datetime-local" aria-invalid={invalid()} aria-describedby={described()} ref={(el: HTMLInputElement) => (el.value = props.value ? localTime(text(props.value)) : '')} />;
            case 'toggle':
                return (
                    <label class="profile-check">
                        <input id={id} name={name} type="checkbox" value="on" ref={(el: HTMLInputElement) => (el.checked = props.value === true)} aria-invalid={invalid()} aria-describedby={described()} />
                        <span>{labelOf(h)}</span>
                    </label>
                );
            case 'select':
                return (
                    <ChoiceSelect
                        id={id}
                        name={name}
                        choices={choices().map((c) => ({ value: c.value, label: c.words }))}
                        none={h.entry ? t('web.profile.edit.none') : undefined}
                        placeholder={t('web.profile.edit.none')}
                        initial={text(props.value)}
                        aria={aria}
                    />
                );
            case 'radio':
            case 'multi_select':
            case 'checkboxes':
                return (
                    <For each={choices()}>
                        {(c) => (
                            <label class="profile-check">
                                <input type={h.widget === 'radio' ? 'radio' : 'checkbox'} name={name} value={c.value} ref={(el: HTMLInputElement) => (el.checked = chosen(c.value))} aria-invalid={invalid()} />
                                <span>{c.words}</span>
                            </label>
                        )}
                    </For>
                );
            case 'range': {
                const r = (props.value ?? {}) as { min?: number; max?: number };
                return (
                    <span class="profile-range">
                        <label>
                            <span>{t('web.profile.edit.from')}</span>
                            <input class="ui-input" name={`${name}.min`} type="number" step="any" ref={(el: HTMLInputElement) => (el.value = String(r.min ?? ''))} aria-invalid={invalid()} />
                        </label>
                        <label>
                            <span>{t('web.profile.edit.to')}</span>
                            <input class="ui-input" name={`${name}.max`} type="number" step="any" ref={(el: HTMLInputElement) => (el.value = String(r.max ?? ''))} aria-invalid={invalid()} />
                        </label>
                    </span>
                );
            }
            default:
                return <input class="ui-input" id={id} name={name} type="text" autocomplete={name === 'display_name' ? 'name' : name === 'handle' ? 'username' : 'off'} aria-invalid={invalid()} aria-describedby={described()} ref={(el: HTMLInputElement) => (el.value = text(props.value))} />;
        }
    };

    const audience = () =>
        h.audience && (
            <div class="profile-audience" data-ui="profile-field-audience">
                <label class="ui-label" for={`${id}-audience`}>
                    {t('form.audience')}
                </label>
                <ChoiceSelect
                    id={`${id}-audience`}
                    name={`${name}.audience`}
                    required
                    choices={h.audience.choices.map((v) => ({ value: v, label: choiceWords('', v) }))}
                    initial={props.audience ?? h.audience.default}
                />
            </div>
        );

    const words = () => (
        <>
            <Show when={help}>
                <span class="muted ui-help" id={`${id}-help`}>
                    {help}
                </span>
            </Show>
            <Show when={problem()}>
                {(w) => (
                    <span class="field-error" id={`${id}-error`} data-ui="field-error">
                        {w()}
                    </span>
                )}
            </Show>
        </>
    );

    // Drawn once: what the person typed stays when una-rs's refusal comes (only the attributes follow it).
    const input = control();
    const said = words();
    const seenBy = audience();
    return (
        <Show
            when={group}
            fallback={
                <div class="ui-field" data-ui="profile-field" data-field={name}>
                    <Show when={h.widget !== 'toggle' && h.widget !== 'date'}>
                        <label class="ui-label" for={id}>
                            {labelOf(h)}
                        </label>
                    </Show>
                    {input}
                    {h.widget === 'date' ? null : said}
                    {seenBy}
                </div>
            }
        >
            <fieldset class="ui-field profile-group" data-ui="profile-field" data-field={name} aria-describedby={described()}>
                <legend class="ui-label">{labelOf(h)}</legend>
                {input}
                {said}
                {seenBy}
            </fieldset>
        </Show>
    );
}

/** The picture and the cover: each replaced or taken off at once, as una-rs answers. */
function Pictures(props: { profile: api.Profile; onProfile: (p: api.Profile) => void }): JSX.Element {
    return (
        <div class="profile-pictures" data-ui="profile-pictures">
            <Picture which="avatar" profile={props.profile} onProfile={props.onProfile} />
            <Picture which="cover" profile={props.profile} onProfile={props.onProfile} />
        </div>
    );
}

function Picture(props: { which: 'avatar' | 'cover'; profile: api.Profile; onProfile: (p: api.Profile) => void }): JSX.Element {
    const [progress, setProgress] = createSignal<number | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    let input: HTMLInputElement | undefined;
    let stop: (() => void) | null = null;
    onCleanup(() => stop?.());
    const id = createUniqueId();
    const path = () => props.profile[props.which];
    const busy = () => progress() !== null;
    const noUpload = () => (can('media.upload') ? undefined : t('problem.permission_denied'));

    const take = async (file: File) => {
        setError(null);
        setProgress(0);
        try {
            const sending = upload(file, setProgress);
            stop = sending.abort;
            const media = await sending.done;
            props.onProfile(await api.setPicture(props.profile.id, props.which, media.id));
            notify({ title: t(`web.profile.picture.set.${props.which}`), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            stop = null;
            setProgress(null);
        }
    };
    const remove = async () => {
        if (busy()) return;
        setError(null);
        setProgress(0);
        try {
            props.onProfile(await api.clearPicture(props.profile.id, props.which));
            notify({ title: t(`web.profile.picture.removed.${props.which}`), kind: 'success' });
            queueMicrotask(() => document.getElementById(`${id}-pick`)?.focus());
        } catch (e) {
            setError(e);
        } finally {
            setProgress(null);
        }
    };
    onSettled(() => {
        input?.addEventListener('change', () => {
            const file = input?.files?.[0];
            if (input) input.value = '';
            if (file) void take(file);
        });
    });

    return (
        <div class={`profile-picture profile-picture-${props.which}`} data-ui={`profile-${props.which}`} role="group" aria-labelledby={`${id}-name`}>
            <span class="ui-label" id={`${id}-name`}>
                {t(`web.profile.picture.${props.which}`)}
            </span>
            <span class="profile-picture-shown" aria-hidden="true">
                <Show when={path()}>
                    <img src={`${path()}?size=${props.which === 'avatar' ? 'thumb' : 'medium'}`} alt="" />
                </Show>
            </span>
            <span class="profile-picture-actions">
                <input ref={(el: HTMLInputElement) => (input = el)} class="visually-hidden" type="file" accept="image/*" tabindex="-1" aria-hidden="true" data-ui={`profile-${props.which}-file`} />
                <button type="button" class="button small" id={`${id}-pick`} data-ui={`profile-${props.which}-pick`} aria-disabled={busy() || noUpload() ? 'true' : undefined} title={noUpload()} onClick={() => busy() || noUpload() || input?.click()}>
                    {path() ? t('web.profile.picture.replace') : t('web.profile.picture.choose')}
                </button>
                <Show when={path() && !busy()}>
                    <button type="button" class="button small" data-ui={`profile-${props.which}-remove`} onClick={() => void remove()}>
                        {t('web.profile.picture.remove')}
                    </button>
                </Show>
                <Show when={busy()}>
                    <span class="muted" role="status" data-ui={`profile-${props.which}-progress`}>
                        {t('web.profile.picture.sending', { percent: Math.round((progress() ?? 0) * 100) })}
                    </span>
                </Show>
            </span>
            <Show when={error() && refusalWords(error())}>
                {(words) => (
                    <span class="field-error" role="alert" data-ui={`profile-${props.which}-error`}>
                        {words()}
                    </span>
                )}
            </Show>
        </div>
    );
}
