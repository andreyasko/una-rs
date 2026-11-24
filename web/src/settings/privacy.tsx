/**
 * Settings > Privacy (docs/web-member-settings.md, "Sections in detail"):
 * the acting profile's audiences in one place. Who can see this profile
 * (`visible_to`, each audience with a line), who can start a conversation
 * with it (`contactable_by`), its fields with a value whose audience the
 * owner may choose (`fields.set_privacy`), and who sees a new post that
 * names none (`/me/content-defaults`). Each saves as it changes; the
 * profile's own form (its header's Edit profile) keeps the same two
 * audiences beside its words. Read from the profile's edit form, which has
 * the audiences chosen. A lazy chunk.
 */
import { createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { has, t } from '../app/i18n';
import { problemText } from '../app/problems';
import { send } from '../app/send';
import { activeProfile } from '../app/session';
import { loadContentDefaults, loadProfileForm, type Form } from './api';
import { DEFAULT_AUDIENCES, FIELD_AUDIENCES, fieldAudienceBody, privacyFields, type FormHint } from './rules';
import { Failed } from './parts';

export function PrivacySection(props: { me: Me }): JSX.Element {
    // The acting profile's: switching profile shows the other's.
    return (
        <Show when={activeProfile(props.me)} keyed>
            {(p) => <Privacy profile={p.id} />}
        </Show>
    );
}

/** A field's label: the site's own words for it, else the field's name. */
const labelOf = (hint: FormHint): string => (hint.label_key && has(hint.label_key) ? t(hint.label_key) : hint.field.replace(/^fields\.(organization\.)?/, ''));

function Privacy(props: { profile: string }): JSX.Element {
    const [form, setForm] = createSignal<Form | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const load = () => {
        setFailure(null);
        return loadProfileForm(props.profile).then(setForm, setFailure);
    };
    void load();
    const values = () => (form()?.values ?? {}) as Record<string, unknown>;
    const fields = () => privacyFields((form()?.fields ?? []) as FormHint[], values());
    const patch = (body: Record<string, unknown>) => send('PATCH', `/profiles/${encodeURIComponent(props.profile)}`, body);
    return (
        <div class="settings-body" data-ui="settings-privacy">
            <Show when={form()} fallback={<Show when={failure()} fallback={<div class="card" aria-busy="true" />}>{(f) => <div class="card"><Failed error={f()} retry={load} /></div>}</Show>}>
                <section class="card" aria-labelledby="privacy-profile-heading">
                    <h2 id="privacy-profile-heading">{t('web.settings.privacy.profile')}</h2>
                    <Choice
                        name="visible_to"
                        legend={t('form.identity.visible_to')}
                        help={t('form.identity.visible_to.help')}
                        choices={FIELD_AUDIENCES}
                        words={(a) => t(`form.identity.visible_to.${a}`)}
                        line={(a) => t(`web.settings.privacy.visible_to.${a}`)}
                        value={String(values().visible_to ?? 'public')}
                        save={(v) => patch({ visible_to: v })}
                    />
                    <Choice
                        name="contactable_by"
                        legend={t('form.identity.contactable_by')}
                        help={t('form.identity.contactable_by.help')}
                        choices={FIELD_AUDIENCES}
                        words={(a) => t(`form.identity.contactable_by.${a}`)}
                        value={String(values().contactable_by ?? 'public')}
                        save={(v) => patch({ contactable_by: v })}
                    />
                </section>
                <section class="card" aria-labelledby="privacy-fields-heading" data-ui="privacy-fields">
                    <h2 id="privacy-fields-heading">{t('web.settings.privacy.fields')}</h2>
                    <Show when={fields().length} fallback={<p class="muted small">{t('web.settings.privacy.fields.none')}</p>}>
                        <p class="muted small">{t('web.settings.privacy.fields.help')}</p>
                        <ul class="rows settings-rows">
                            <For each={fields()}>{(f) => <FieldAudience hint={f.hint} audience={f.audience} save={(a) => patch(fieldAudienceBody(f.hint, a))} />}</For>
                        </ul>
                    </Show>
                </section>
            </Show>
            <Defaults />
        </div>
    );
}

/** A choice of audience saved as it changes: back to what it was, with why, when una-rs refuses it. */
function Choice(props: { name: string; legend: string; help?: string; choices: readonly string[]; words: (a: string) => string; line?: (a: string) => string; value: string; save: (v: string) => Promise<unknown> }): JSX.Element {
    const [value, setValue] = createSignal(props.value);
    const [busy, setBusy] = createSignal(false);
    const [said, setSaid] = createSignal('');
    const [error, setError] = createSignal('');
    const id = `privacy-${props.name}`;
    const change = async (v: string) => {
        const was = value();
        setValue(v);
        setBusy(true);
        setError('');
        setSaid('');
        try {
            await props.save(v);
            setSaid(t('web.settings.saved'));
        } catch (e) {
            setValue(was);
            setError(problemText(e));
        } finally {
            setBusy(false);
        }
    };
    return (
        <fieldset class="choices settings-choice" data-ui="privacy-choice" data-name={props.name} aria-busy={busy() ? 'true' : undefined} aria-describedby={[props.help ? `${id}-help` : '', error() ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined}>
            <legend class="ui-label">{props.legend}</legend>
            <Show when={props.help}>
                <p class="muted small" id={`${id}-help`}>
                    {props.help}
                </p>
            </Show>
            <For each={props.choices}>
                {(a) => (
                    <label class="choice">
                        <input type="radio" name={id} value={a} data-ui="privacy-option" checked={value() === a} onChange={() => void change(a)} />
                        <span>
                            {props.words(a)}
                            <Show when={props.line}>
                                {(line) => <span class="muted small settings-choice-line">{line()(a)}</span>}
                            </Show>
                        </span>
                    </label>
                )}
            </For>
            <p class="muted small" role="status" data-ui="privacy-said">
                {said()}
            </p>
            <Show when={error()}>
                <p class="form-error" role="alert" id={`${id}-error`} data-ui="form-error">
                    {error()}
                </p>
            </Show>
        </fieldset>
    );
}

/** One field's audience: its label and the select, saved as it changes. */
function FieldAudience(props: { hint: FormHint; audience: string; save: (a: string) => Promise<unknown> }): JSX.Element {
    const [error, setError] = createSignal('');
    const [said, setSaid] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    const id = `privacy-field-${props.hint.field.replace(/[^a-z0-9_-]/gi, '-')}`;
    let was = props.audience;
    const change = async (select: HTMLSelectElement) => {
        const v = select.value;
        setBusy(true);
        setError('');
        setSaid('');
        try {
            await props.save(v);
            was = v;
            setSaid(t('web.settings.saved'));
        } catch (e) {
            select.value = was;
            setError(problemText(e));
        } finally {
            setBusy(false);
        }
    };
    return (
        <li class="settings-row" data-ui="privacy-field" data-field={props.hint.entry?.name ?? props.hint.field}>
            <div class="settings-row-head">
                <label class="grow" for={id}>
                    <strong>{labelOf(props.hint)}</strong>
                </label>
                <select class="ui-input settings-select" id={id} data-ui="privacy-field-audience" aria-busy={busy() ? 'true' : undefined} aria-describedby={error() ? `${id}-error` : undefined} ref={(el: HTMLSelectElement) => queueMicrotask(() => (el.value = props.audience))} onChange={(e) => void change(e.currentTarget)}>
                    <For each={props.hint.audience?.choices ?? FIELD_AUDIENCES}>{(a) => <option value={a}>{has(`form.audience.${a}`) ? t(`form.audience.${a}`) : a}</option>}</For>
                </select>
            </div>
            <span class="muted small" role="status">
                {said()}
            </span>
            <Show when={error()}>
                <span class="field-error" id={`${id}-error`} data-ui="field-error">
                    {error()}
                </span>
            </Show>
        </li>
    );
}

/** Who sees a new post that names no audience, outside a group: the acting profile's default. */
function Defaults(): JSX.Element {
    const [audience, setAudience] = createSignal<string | null>(null);
    const [failure, setFailure] = createSignal<unknown>(null);
    const load = () => {
        setFailure(null);
        return loadContentDefaults().then((d) => setAudience(d.audience), setFailure);
    };
    void load();
    return (
        <section class="card" aria-labelledby="privacy-defaults-heading" data-ui="privacy-defaults">
            <h2 id="privacy-defaults-heading">{t('web.settings.privacy.defaults')}</h2>
            <Show when={audience()} keyed fallback={<Show when={failure()} fallback={<p aria-busy="true" />}>{(f) => <Failed error={f()} retry={load} />}</Show>}>
                {(a) => (
                    <Choice
                        name="audience"
                        legend={t('web.settings.privacy.defaults.legend')}
                        help={t('web.settings.privacy.defaults.help')}
                        choices={DEFAULT_AUDIENCES}
                        words={(x) => t(`form.audience.${x}`)}
                        value={a}
                        save={(v) => send('PUT', '/me/content-defaults', { audience: v })}
                    />
                )}
            </Show>
        </section>
    );
}
