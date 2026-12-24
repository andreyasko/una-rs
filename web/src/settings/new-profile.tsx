/**
 * Settings > Your profiles > New profile (`/settings/profiles/new`;
 * docs/web-member-settings.md, "Sections in detail"): the form
 * `identity.new_profile` as `GET /forms/…` draws it, the kind first (an
 * organization unless a person is chosen), the name, a handle, who sees it
 * and who may contact it, then the site's fields shown at sign-up for that
 * kind. Made (`POST /profiles`), the session acts as it and goes to its page.
 * Refused, each problem is said at its field, or above the buttons
 * (`profile_limit`, `permission_denied`). A lazy chunk.
 */
import { createSignal, For, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { type Me, type Schemas } from '../app/api';
import { switchProfile } from '../app/auth';
import { profilePath } from '../app/embedded';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import { fieldText, problemText } from '../app/problems';
import { useNavigate } from '../app/router';
import { send } from '../app/send';
import { loadNewProfileForm, type Form } from './api';
import { FIELD_AUDIENCES, newProfileBody, shownFor, type FormHint } from './rules';
import { ChoiceSelect } from '../ui/form-controls';
import { Failed } from './parts';
import { Wait } from '../ui/wait';

/** The form's own fields, drawn here in this order; the site's follow them. */
const OWN = ['kind', 'display_name', 'handle', 'visible_to', 'contactable_by'];
/** Widgets this form doesn't draw (they need more than a field: an upload, a group). */
const UNSHOWN = new Set(['hidden', 'media', 'context', 'poll', 'password']);
const INPUTS: Record<string, string> = { email: 'email', number: 'number', date: 'date', date_time: 'datetime-local' };

/** A field's words: the site's label for its own fields, the form's for the profile's; and its help line. */
function wording(hint: FormHint): { label: string; help: string | null } {
    const keys = hint.label_key ? [hint.label_key] : [`form.identity.new_profile.${hint.field}`, `form.identity.${hint.field}`, `form.${hint.field}`];
    const label = keys.find(has);
    const help = keys.map((k) => `${k}.help`).find(has);
    return { label: label ? t(label) : hint.field.replace(/^fields\.(organization\.)?/, ''), help: help ? t(help) : null };
}
const errorField = (hint: FormHint) => (hint.entry ? `${hint.entry.list}.${hint.entry.name}` : hint.field);

export function NewProfile(props: { me: Me }): JSX.Element {
    const navigate = useNavigate();
    const [form, setForm] = createSignal<Form | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    const [kind, setKind] = createSignal('organization');
    let root: HTMLFormElement | undefined;
    const load = () => {
        setFailure(null);
        return loadNewProfileForm().then(setForm, setFailure);
    };
    queueMicrotask(() => void load());
    const hints = () => ((form()?.fields ?? []) as FormHint[]).filter((h) => !UNSHOWN.has(h.widget));
    const sites = () => hints().filter((h) => !OWN.includes(h.field) && (!h.when || h.when.equals === kind()));
    const shownFields = () => [...OWN, ...sites().map(errorField)];

    const submit = async (e: SubmitEvent) => {
        e.preventDefault();
        if (busy() || !root) return;
        const values = new FormData(root);
        setBusy(true);
        setError(null);
        try {
            const made = await send<Schemas['Profile']>('POST', '/profiles', newProfileBody(hints().filter((h) => shownFor(h, values)), values));
            await switchProfile(made.id).catch(() => {});
            notify({ title: t('web.settings.profiles.made', { name: made.display_name }), kind: 'success' });
            navigate(profilePath(made));
        } catch (err) {
            setError(err);
            queueMicrotask(() => (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>('[data-ui="new-profile-error"]'))?.focus());
        } finally {
            setBusy(false);
        }
    };
    const other = () => {
        const e = error();
        if (!e) return '';
        return shownFields().some((f) => fieldText(e, f)) ? '' : problemText(e);
    };

    const field = (h: FormHint) => {
        const w = wording(h);
        const id = `new-profile-${h.field.replace(/[^a-z0-9_-]/gi, '-')}`;
        const wrong = () => fieldText(error(), errorField(h));
        const described = () => [w.help ? `${id}-help` : '', wrong() ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined;
        const invalid = () => (wrong() ? 'true' : undefined);
        // Getters, so a problem coming or going changes the select's attributes without making it again.
        const aria = {
            get 'aria-describedby'() {
                return described();
            },
            get 'aria-invalid'() {
                return invalid();
            },
        };
        const audience = h.field === 'visible_to' || h.field === 'contactable_by';
        const required = h.field === 'display_name' || h.required === true;
        const choices = (): { value: string; words: string }[] =>
            h.field === 'visible_to' || h.field === 'contactable_by' ? FIELD_AUDIENCES.map((a) => ({ value: a, words: t(`form.identity.${h.field}.${a}`) })) : (h.choices ?? []).map((c) => ({ value: c.value, words: has(c.label_key) ? t(c.label_key) : c.value }));
        const notes = (
            <>
                <Show when={w.help}>
                    <span class="muted small" id={`${id}-help`}>
                        {w.help}
                    </span>
                </Show>
                <Show when={wrong()}>
                    {(m) => (
                        <span class="field-error" id={`${id}-error`} data-ui="field-error">
                            {m()}
                        </span>
                    )}
                </Show>
            </>
        );
        if (h.widget === 'radio' || h.widget === 'multi_select' || h.widget === 'checkboxes') {
            return (
                <fieldset class="ui-field choices" data-ui="new-profile-field" data-field={h.field} aria-describedby={described()}>
                    <legend class="ui-label">{w.label}</legend>
                    <For each={choices()}>
                        {(c) => (
                            <label class="choice">
                                <input type={h.widget === 'radio' ? 'radio' : 'checkbox'} name={h.field} value={c.value} required={h.widget === 'radio' && required} />
                                <span>{c.words}</span>
                            </label>
                        )}
                    </For>
                    {notes}
                </fieldset>
            );
        }
        if (h.widget === 'toggle') {
            return (
                <div class="ui-field" data-ui="new-profile-field" data-field={h.field}>
                    <label class="choice">
                        <input type="checkbox" id={id} name={h.field} value="true" required={required} aria-describedby={described()} aria-invalid={invalid()} />
                        <span>{w.label}</span>
                    </label>
                    {notes}
                </div>
            );
        }
        if (h.widget === 'range') {
            return (
                <fieldset class="ui-field" data-ui="new-profile-field" data-field={h.field} aria-describedby={described()}>
                    <legend class="ui-label">{w.label}</legend>
                    <span class="ui-row">
                        <input class="ui-input" type="number" step="any" name={`${h.field}.min`} required={required} aria-label={t('web.profile.edit.from')} />
                        <span aria-hidden="true">–</span>
                        <input class="ui-input" type="number" step="any" name={`${h.field}.max`} required={required} aria-label={t('web.profile.edit.to')} />
                    </span>
                    {notes}
                </fieldset>
            );
        }
        return (
            <div class="ui-field" data-ui="new-profile-field" data-field={h.field}>
                <label class="ui-label" for={id}>
                    {w.label}
                </label>
                <Switch
                    fallback={
                        <input
                            class="ui-input"
                            type={INPUTS[h.widget] ?? 'text'}
                            step={h.widget === 'number' ? 'any' : undefined}
                            autocomplete={h.field === 'display_name' ? (kind() === 'organization' ? 'organization' : 'name') : h.field === 'handle' ? 'off' : undefined}
                            id={id}
                            name={h.field}
                            required={required}
                            aria-describedby={described()}
                            aria-invalid={invalid()}
                            ref={(el: HTMLInputElement) => h.field === 'display_name' && queueMicrotask(() => el.focus())}
                        />
                    }
                >
                    <Match when={h.widget === 'textarea' || h.widget === 'rich_text'}>
                        <textarea class="ui-input" rows="3" id={id} name={h.field} required={required} aria-describedby={described()} aria-invalid={invalid()} />
                    </Match>
                    <Match when={h.widget === 'select'}>
                        <ChoiceSelect
                            id={id}
                            name={h.field}
                            required={required || audience}
                            choices={choices().map((c) => ({ value: c.value, label: c.words }))}
                            // Who sees the field and who may write have no "not set": they start at the first choice.
                            initial={audience ? choices()[0]?.value : undefined}
                            placeholder={t('web.form.none')}
                            none={t('web.form.none')}
                            aria={aria}
                        />
                    </Match>
                </Switch>
                {notes}
            </div>
        );
    };
    const own = (name: string) => hints().find((h) => h.field === name);

    return (
        <div class="settings-body" data-ui="new-profile">
            <Show when={form()} fallback={<Show when={failure()} fallback={<Wait class="card" />}>{(f) => <div class="card"><Failed error={f()} retry={load} /></div>}</Show>}>
                {(f) => (
                    <Show when={f().allowed && props.me.permissions.includes('identity.profiles.create')} fallback={<p class="card muted" data-ui="profiles-cannot">{t('web.settings.profiles.cannot')}</p>}>
                        <form class="card stack settings-form-wide" data-ui="new-profile-form" ref={(el: HTMLFormElement) => (root = el)} onSubmit={(e) => void submit(e)} novalidate>
                            <fieldset class="ui-field choices" data-ui="new-profile-field" data-field="kind">
                                <legend class="ui-label">{t('form.identity.new_profile.kind')}</legend>
                                <For each={['organization', 'person']}>
                                    {(k) => (
                                        <label class="choice">
                                            <input type="radio" name="kind" value={k} data-ui="new-profile-kind" checked={kind() === k} onChange={() => setKind(k)} />
                                            <span>{t(`form.identity.new_profile.kind.${k}`)}</span>
                                        </label>
                                    )}
                                </For>
                                <Show when={fieldText(error(), 'kind')}>{(m) => <span class="field-error" data-ui="field-error">{m()}</span>}</Show>
                            </fieldset>
                            <For each={['display_name', 'handle', 'visible_to', 'contactable_by']}>{(name) => <Show when={own(name)}>{(h) => field(h())}</Show>}</For>
                            <For each={sites()} keyed={(h) => h.field}>
                                {(h) => field(h())}
                            </For>
                            <Show when={other()}>
                                <p class="form-error" role="alert" tabindex="-1" data-ui="new-profile-error">
                                    {other()}
                                </p>
                            </Show>
                            <div class="actions start">
                                <button type="submit" class="button primary" data-ui="new-profile-save" aria-disabled={busy() ? 'true' : undefined}>
                                    {t('web.settings.profiles.make')}
                                </button>
                                <a class="button" href="/settings/profiles" data-ui="new-profile-cancel">
                                    {t('web.cancel')}
                                </a>
                            </div>
                        </form>
                    </Show>
                )}
            </Show>
        </div>
    );
}
