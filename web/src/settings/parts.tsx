/**
 * What settings' sections share: a refusal's code, a failed load with Try
 * again, a field's error line.
 */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';

export const problemCode = (e: unknown): string | null => (e && typeof e === 'object' && 'code' in e ? String((e as { code: unknown }).code) : null);

export function Failed(props: { error: unknown; retry: () => unknown }): JSX.Element {
    return (
        <>
            <p class="form-error" role="alert">
                {problemText(props.error)}
            </p>
            <button type="button" class="button small" onClick={() => void props.retry()}>
                {t('web.retry')}
            </button>
        </>
    );
}

/** A field's error, under it, named for `aria-describedby`. */
export function FieldError(props: { id: string; text: string | null | undefined }): JSX.Element {
    return (
        <Show when={props.text}>
            {(w) => (
                <span class="field-error" id={props.id} data-ui="field-error">
                    {w()}
                </span>
            )}
        </Show>
    );
}
