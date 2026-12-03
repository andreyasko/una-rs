/**
 * The fields of a sign-up as `GET /forms/{name}` hints them, and the
 * agreement under the form: what the sign-up page (`identity.register`)
 * and the sign-up a provider gave too little for
 * (`identity.external_signup`, pages/external.tsx) draw alike. A field's
 * words come from the catalog by the form's name (app/external.ts,
 * `labelKeys`), a problem with it from the API's answer, said under it and
 * named by `aria-describedby`. Loaded with those pages only.
 */
import { For, Match, Show, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { errorField, labelKeys, MARK, noticeParts, type Hint } from '../app/external';
import { has, t } from '../app/i18n';
import { fieldText } from '../app/problems';

export type Form = Schemas['Form'];

/** Widgets a sign-up never shows: they need pickers these pages don't load. The password is the sign-up page's own. */
export const UNSHOWN = new Set(['media', 'context', 'poll']);
const INPUTS: Record<string, string> = { email: 'email', number: 'number', date: 'date', date_time: 'datetime-local', password: 'password' };
const AUTOCOMPLETE: Record<string, string> = { display_name: 'name', handle: 'username', email: 'email', password: 'new-password' };

/** The words of a field: its label, and its help line where the catalog has one. */
function wording(form: string, hint: Hint): { label: string; help: string | null } {
    const keys = labelKeys(form, hint);
    const label = keys.find(has);
    const help = keys.map((k) => `${k}.help`).find(has);
    return { label: label ? t(label) : hint.field, help: help ? t(help) : null };
}

/** The fields the form's schema says the request can't go without. */
export function requiredOf(form: Form): Set<string> {
    const schema = form.schema as { required?: unknown } | null | undefined;
    return new Set(Array.isArray(schema?.required) ? schema.required.filter((f): f is string => typeof f === 'string') : []);
}

/**
 * One field, drawn by its widget. `initial` is set once, as the element is made: set as a property again it would
 * replace what was typed.
 */
export function FormField(props: { form: string; hint: Hint; error: unknown; required: boolean; initial?: string }): JSX.Element {
    const h = props.hint;
    const w = wording(props.form, h);
    const id = `signup-${h.field}`;
    const wrong = () => fieldText(props.error, errorField(h));
    const described = () => [w.help ? `${id}-help` : '', wrong() ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined;
    const invalid = () => (wrong() ? 'true' : undefined);
    const choices = h.choices ?? [];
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
            <fieldset class="ui-field" aria-describedby={described()}>
                <legend class="ui-label">{w.label}</legend>
                <For each={choices}>
                    {(c) => (
                        <label class="choice">
                            <input type={h.widget === 'radio' ? 'radio' : 'checkbox'} name={h.field} value={c.value} required={h.widget === 'radio' && props.required} />
                            <span>{t(c.label_key)}</span>
                        </label>
                    )}
                </For>
                {notes}
            </fieldset>
        );
    }
    if (h.widget === 'toggle') {
        return (
            <div class="ui-field">
                <label class="choice">
                    <input type="checkbox" id={id} name={h.field} required={props.required} aria-describedby={described()} aria-invalid={invalid()} value="true" />
                    <span>{w.label}</span>
                </label>
                {notes}
            </div>
        );
    }
    if (h.widget === 'range') {
        return (
            <fieldset class="ui-field" aria-describedby={described()}>
                <legend class="ui-label">{w.label}</legend>
                <span class="ui-row">
                    <input class="ui-input" type="number" step="any" name={`${h.field}.min`} required={props.required} aria-label={t('web.external.signup.from')} />
                    <span aria-hidden="true">–</span>
                    <input class="ui-input" type="number" step="any" name={`${h.field}.max`} required={props.required} aria-label={t('web.external.signup.to')} />
                </span>
                {notes}
            </fieldset>
        );
    }
    return (
        <label class="ui-field">
            <span class="ui-label">{w.label}</span>
            <Switch
                fallback={
                    <input
                        class="ui-input"
                        type={INPUTS[h.widget] ?? 'text'}
                        step={h.widget === 'number' ? 'any' : undefined}
                        autocomplete={AUTOCOMPLETE[h.field]}
                        id={id}
                        name={h.field}
                        required={props.required}
                        aria-describedby={described()}
                        aria-invalid={invalid()}
                        ref={(el) => props.initial !== undefined && (el.value = props.initial)}
                    />
                }
            >
                <Match when={h.widget === 'textarea' || h.widget === 'rich_text'}>
                    <textarea class="ui-input" rows="3" id={id} name={h.field} required={props.required} aria-describedby={described()} aria-invalid={invalid()} />
                </Match>
                <Match when={h.widget === 'select'}>
                    <select class="ui-input" id={id} name={h.field} required={props.required} aria-describedby={described()} aria-invalid={invalid()}>
                        <option value="" />
                        <For each={choices}>{(c) => <option value={c.value}>{t(c.label_key)}</option>}</For>
                    </select>
                </Match>
            </Switch>
            {notes}
        </label>
    );
}

/** A message whose `{name}` arguments are links, as the catalog words it: the agreement under a sign-up. */
export function Linked(props: { message: string; links: { name: string; path: string; label_key: string }[]; newTab?: boolean; ui?: string; class?: string }): JSX.Element {
    return (
        <p class={props.class ?? 'muted small center notice'} data-ui={props.ui}>
            <For each={noticeParts(t(props.message, Object.fromEntries(props.links.map((l) => [l.name, MARK + l.name + MARK]))))}>
                {(part) => {
                    const to = props.links.find((l) => l.name === part.link);
                    return to ? (
                        // A new tab where following it here would lose what was typed.
                        <a href={to.path} target={props.newTab ? '_blank' : undefined} rel={props.newTab ? 'noopener' : undefined}>
                            {t(to.label_key)}
                        </a>
                    ) : (
                        <>{part.text ?? ''}</>
                    );
                }}
            </For>
        </p>
    );
}

/** The form's agreement (`notice`), with its links opening in a new tab. */
export function FormNotice(props: { form: Form }): JSX.Element {
    return <Show when={props.form.notice}>{(n) => <Linked message={n().key} links={n().links} newTab ui="signup-notice" />}</Show>;
}
