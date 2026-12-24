/**
 * Studio's dialogs over the work: a form (a new role, a role's wording)
 * and a question before something that can't be undone (deleting a role).
 * Both are the dialog wrapper's `Prompt`: opened by the screen, not closed
 * by a stray press outside; Escape, the close icon and Cancel give up, and
 * focus goes back to the button that opened it. A form is submitted once,
 * however often its button is pressed, also as the dialog fades.
 */
import { createEffect, createMemo, createUniqueId, flush, Show, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Prompt } from '../ui/dialog';
import { t } from '../app/i18n';
import { ProblemNote } from './load';

export function FormDialog(props: {
    open: boolean;
    title: string;
    description?: string;
    submit: string;
    busy: boolean;
    error: unknown;
    onSubmit: (form: FormData) => void;
    onClose: () => void;
    children: JSX.Element;
    ui: string;
    danger?: boolean;
    noValidate?: boolean;
}): JSX.Element {
    return (
        <Prompt open={props.open} title={props.title} description={props.description} closeLabel={t('web.close')} onDismiss={() => props.onClose()}>
            <form
                class="stack"
                data-ui={props.ui}
                novalidate={props.noValidate}
                onSubmit={(e) => {
                    e.preventDefault();
                    if (props.busy || !props.open) return;
                    props.onSubmit(new FormData(e.currentTarget));
                    // The screen is busy now: known to a press that comes before the page has drawn it.
                    flush();
                }}
            >
                {props.children}
                <ProblemNote error={props.error} ui={`${props.ui}-error`} />
                <div class="actions">
                    <button type="button" class="button" onClick={() => props.onClose()}>
                        {t('web.cancel')}
                    </button>
                    <button type="submit" class={props.danger ? 'button danger' : 'button primary'} aria-disabled={props.busy ? 'true' : undefined} data-ui={`${props.ui}-submit`}>
                        {props.submit}
                    </button>
                </div>
            </form>
        </Prompt>
    );
}

/** A labelled text field for a dialog's form: its help and its error (the form's own or una-rs's) both said, by id. */
export function TextField(props: {
    name: string;
    label: string;
    value?: string;
    help?: string;
    required?: boolean;
    maxlength?: number;
    pattern?: string;
    error?: string | null;
    inputmode?: 'text' | 'numeric' | 'decimal';
}): JSX.Element {
    const id = `d-${props.name}-${createUniqueId()}`;
    const describedBy = () => [props.help ? `${id}-help` : '', props.error ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined;
    // Evaluate the initial value in the component body (never inside the ref callback) so Solid 2
    // lazy prop memos are never created inside `runRefCallback`.
    const value = createMemo(() => props.value ?? '');
    const initial = untrack(value);
    let input: HTMLInputElement | undefined;
    createEffect(value, (next, before) => {
        // The first value is the ref's: an effect runs later, and would wipe what was typed meanwhile.
        if (input && before !== undefined && next !== before) input.value = next;
    });
    return (
        <div class="ui-field" data-field={props.name}>
            <label class="ui-label" for={id}>
                {props.label}
            </label>
            <input
                ref={(el: HTMLInputElement) => {
                    input = el;
                    el.value = initial;
                }}
                id={id}
                class="ui-input"
                name={props.name}
                required={props.required}
                maxlength={props.maxlength}
                pattern={props.pattern}
                inputmode={props.inputmode}
                aria-describedby={describedBy()}
                aria-invalid={props.error ? 'true' : undefined}
            />
            <Show when={props.help}>
                <span class="ui-help" id={`${id}-help`}>
                    {props.help}
                </span>
            </Show>
            <Show when={props.error}>
                <span class="field-error" id={`${id}-error`} data-ui="field-error">
                    {props.error}
                </span>
            </Show>
        </div>
    );
}

/** Focuses the first field a dialog's form marks invalid, once it is drawn. */
export function focusInvalid(ui: string) {
    requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-ui="${ui}"] [aria-invalid="true"]`)?.focus());
}
