/**
 * The fields of a sign-up as `GET /forms/{name}` hints them, and the
 * agreement under the form: what the sign-up page (`identity.register`)
 * and the sign-up a provider gave too little for
 * (`identity.external_signup`, pages/external.tsx) draw alike. A field's
 * words come from the catalog by the form's name (app/external.ts,
 * `labelKeys`), a problem with it from the API's answer, said under it and
 * named by `aria-describedby` until the field is edited. The fields a
 * value is typed, picked or chosen in are UI SDK's (ui/form-controls.tsx),
 * so they state and check their rules as they are filled in, and an agent
 * sees each as one control. Loaded with those pages only.
 */
import { createMemo, createSignal, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Schemas } from '../app/api';
import { errorField, labelKeys, MARK, noticeParts, type Hint } from '../app/external';
import { has, t } from '../app/i18n';
import { fieldText } from '../app/problems';
import { unreadable } from '../forms/unfinished';
import { DATE_WORDS } from '../app/control-words';
import { ChoiceControl, DateControl, PasswordControl, TextControl, type Problems, type Rule } from '../ui/form-controls';

export type Form = Schemas['Form'];

/** Widgets a sign-up never shows: they need pickers these pages don't load. */
export const UNSHOWN = new Set(['media', 'context', 'poll']);
const TYPES: Record<string, 'email' | 'number'> = { email: 'email', number: 'number' };
const AUTOCOMPLETE: Record<string, string> = { display_name: 'name', handle: 'username', email: 'email' };

/** The words of a field: its label, its help line and its placeholder (an example of what goes in), where the catalog has them. */
function wording(form: string, hint: Hint): { label: string; help: string | null; placeholder: string | null } {
    const keys = labelKeys(form, hint);
    const label = keys.find(has);
    const help = keys.map((k) => `${k}.help`).find(has);
    const placeholder = keys.map((k) => `${k}.placeholder`).find(has);
    return { label: label ? t(label) : hint.field, help: help ? t(help) : null, placeholder: placeholder ? t(placeholder) : null };
}

/** The fields the form's schema says the request can't go without. */
export function requiredOf(form: Form): Set<string> {
    const schema = form.schema as { required?: unknown } | null | undefined;
    return new Set(Array.isArray(schema?.required) ? schema.required.filter((f): f is string => typeof f === 'string') : []);
}

/** A property of the form's schema: its lengths, which a setting may decide (a new password's). */
export function propertyOf(form: Form, field: string): { minLength?: number; maxLength?: number } {
    const p = (form.schema as { properties?: Record<string, unknown> } | null | undefined)?.properties?.[field];
    const n = (v: unknown) => (typeof v === 'number' ? v : undefined);
    return p && typeof p === 'object' ? { minLength: n((p as Record<string, unknown>).minLength), maxLength: n((p as Record<string, unknown>).maxLength) } : {};
}

/** What the form holds that can't be read, as una-rs would refuse it: it never reaches una-rs, so it is said here. Null when all can. */
export function unread(root: HTMLFormElement, values: FormData, hints: Hint[]): Problem | null {
    const held = unreadable(root, values, hints);
    return held.length ? new Problem(422, 'invalid_input', held.map(({ hint, code }) => ({ field: errorField(hint), code, message: '' }))) : null;
}

/** The rules of a new password, as the form's schema gives them. */
export function passwordRules(property: { minLength?: number }): Rule[] {
    const min = property.minLength;
    // A getter: a plural's words come once its renderer has loaded.
    return min ? [{ get label() { return t('web.password.min', { count: min }); }, test: (v: string) => [...v].length >= min }] : [];
}

/** Words for the browser's own checks of a field. */
function problemsOf(widget: string, rules: Rule[]): Problems {
    const problems: Problems = { valueMissing: t('problem.required') };
    if (widget === 'email') problems.typeMismatch = t('problem.invalid_email');
    if (widget === 'number') problems.badInput = t('problem.invalid');
    const rule = rules[0];
    if (rule) Object.defineProperty(problems, 'tooShort', { get: () => rule.label, enumerable: true });
    return problems;
}

export const PASSWORD_WORDS = () => ({ show: t('web.password.show'), rules: t('web.password.rules'), met: t('web.password.met'), unmet: t('web.password.unmet') });

/**
 * One field, drawn by its widget. `initial` is set once, as the element is made: set as a property again it would
 * replace what was typed. The server's problem with the field shows until the field is edited, then the field's own
 * checks follow what is typed. `property` is the field's in the form's schema (a new password's lengths).
 */
export function FormField(props: { form: string; hint: Hint; error: unknown; required: boolean; initial?: string; property?: { minLength?: number; maxLength?: number } }): JSX.Element {
    const h = props.hint;
    const w = wording(props.form, h);
    const id = `signup-${h.field}`;
    // Edited since the server answered: its word on the field no longer holds.
    const [edited, setEdited] = createSignal<unknown>(null);
    const wrong = createMemo(() => (edited() === props.error ? null : fieldText(props.error, errorField(h))));
    const edit = () => setEdited(() => props.error);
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
    const common = { id, name: h.field, label: w.label, help: w.help, required: props.required, ui: `field-${h.field}`, onEdit: edit };
    if (h.widget === 'password') {
        const rules = passwordRules(props.property ?? {});
        return (
            <PasswordControl
                {...common}
                error={wrong()}
                placeholder={w.placeholder}
                minLength={props.property?.minLength}
                maxLength={props.property?.maxLength}
                rules={rules}
                problems={problemsOf('password', rules)}
                words={PASSWORD_WORDS()}
            />
        );
    }
    if (h.widget === 'select') {
        return (
            <ChoiceControl
                {...common}
                error={wrong()}
                choices={choices.map((c) => ({ value: c.value, label: t(c.label_key) }))}
                placeholder={w.placeholder ?? t('web.form.none')}
                none={t('web.form.none')}
                initial={props.initial}
                problems={problemsOf('select', [])}
            />
        );
    }
    if (h.widget === 'date') {
        // The calendar's year select spans these, so a birthday's year is a choice away.
        const later = new Date().getFullYear() + 10;
        return (
            <DateControl
                {...common}
                error={wrong()}
                locale={document.documentElement.lang || undefined}
                min="1900-01-01"
                max={`${later}-12-31`}
                initial={props.initial}
                problems={{ ...problemsOf('date', []), rangeUnderflow: t('problem.invalid'), rangeOverflow: t('problem.invalid') }}
                words={DATE_WORDS()}
            />
        );
    }
    if (h.widget === 'text' || h.widget === 'email' || h.widget === 'number') {
        return (
            <TextControl
                {...common}
                error={wrong()}
                type={TYPES[h.widget] ?? 'text'}
                step={h.widget === 'number' ? 'any' : undefined}
                autocomplete={AUTOCOMPLETE[h.field]}
                placeholder={w.placeholder}
                maxLength={props.property?.maxLength}
                initial={props.initial}
                problems={problemsOf(h.widget, [])}
            />
        );
    }
    if (h.widget === 'radio' || h.widget === 'multi_select' || h.widget === 'checkboxes') {
        // A press on a radio doesn't take it off again: an optional one starts at a choice that says none.
        const optional = h.widget === 'radio' && !props.required;
        return (
            <fieldset class="ui-field" aria-describedby={described()} onChange={edit}>
                <legend class="ui-label">{w.label}</legend>
                <For each={optional ? [{ value: '', label_key: 'web.form.none' }, ...choices] : choices}>
                    {(c) => (
                        <label class="choice">
                            <input type={h.widget === 'radio' ? 'radio' : 'checkbox'} name={h.field} value={c.value} required={h.widget === 'radio' && props.required} aria-invalid={invalid()} ref={(el: HTMLInputElement) => (el.checked = optional && c.value === '')} />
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
                    <input type="checkbox" id={id} name={h.field} required={props.required} aria-describedby={described()} aria-invalid={invalid()} value="true" onChange={edit} />
                    <span>{w.label}</span>
                </label>
                {notes}
            </div>
        );
    }
    if (h.widget === 'range') {
        return (
            <fieldset class="ui-field" aria-describedby={described()} onInput={edit}>
                <legend class="ui-label">{w.label}</legend>
                <span class="ui-row">
                    <input class="ui-input" type="number" step="any" name={`${h.field}.min`} required={props.required} aria-invalid={invalid()} aria-label={t('web.external.signup.from')} />
                    <span aria-hidden="true">–</span>
                    <input class="ui-input" type="number" step="any" name={`${h.field}.max`} required={props.required} aria-invalid={invalid()} aria-label={t('web.external.signup.to')} />
                </span>
                {notes}
            </fieldset>
        );
    }
    // Several lines, and kinds of value these pages draw as plain text (a date and time).
    const multiline = h.widget === 'textarea' || h.widget === 'rich_text';
    return (
        <label class="ui-field">
            <span class="ui-label">{w.label}</span>
            <Show
                when={multiline}
                fallback={
                    <input
                        class="ui-input"
                        type={h.widget === 'date_time' ? 'datetime-local' : 'text'}
                        id={id}
                        name={h.field}
                        placeholder={w.placeholder ?? undefined}
                        required={props.required}
                        aria-describedby={described()}
                        aria-invalid={invalid()}
                        onInput={edit}
                        ref={(el) => props.initial !== undefined && (el.value = props.initial)}
                    />
                }
            >
                <textarea class="ui-input" rows="3" id={id} name={h.field} placeholder={w.placeholder ?? undefined} required={props.required} aria-describedby={described()} aria-invalid={invalid()} onInput={edit} />
            </Show>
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
