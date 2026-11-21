/**
 * Studio's dialogs over the work: a form (a new role, a role's wording)
 * and a question before something that can't be undone (deleting a role).
 * Both are the dialog wrapper's `Prompt`: opened by the screen, not closed
 * by a stray press outside; Escape, the close icon and Cancel give up, and
 * focus goes back to the button that opened it.
 */
import { createUniqueId, Show } from 'solid-js';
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
}): JSX.Element {
    return (
        <Prompt open={props.open} title={props.title} description={props.description} closeLabel={t('web.close')} onDismiss={() => props.onClose()}>
            <form
                class="stack"
                data-ui={props.ui}
                onSubmit={(e) => {
                    e.preventDefault();
                    if (!props.busy) props.onSubmit(new FormData(e.currentTarget));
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

/** A labelled text field for a dialog's form. */
export function TextField(props: { name: string; label: string; value?: string; help?: string; required?: boolean; maxlength?: number; pattern?: string; error?: string | null }): JSX.Element {
    const id = `d-${props.name}-${createUniqueId()}`;
    return (
        <div class="ui-field">
            <label class="ui-label" for={id}>
                {props.label}
            </label>
            <input
                id={id}
                class="ui-input"
                name={props.name}
                value={props.value ?? ''}
                required={props.required}
                maxlength={props.maxlength}
                pattern={props.pattern}
                aria-describedby={props.help || props.error ? `${id}-help` : undefined}
                aria-invalid={props.error ? 'true' : undefined}
            />
            <Show when={props.help || props.error}>
                <span class={props.error ? 'field-error' : 'ui-help'} id={`${id}-help`}>
                    {props.error ?? props.help}
                </span>
            </Show>
        </div>
    );
}
