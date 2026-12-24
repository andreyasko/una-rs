/**
 * "Are you sure?" before a group's write that is hard to take back: removing
 * or banning a member, giving the group away, deleting it. The dialog
 * wrapper's `Prompt`, opened on Cancel so Enter doesn't confirm by accident;
 * Escape, the close icon and Cancel give up, and focus goes back to what
 * opened it. With `typed`, the button waits until that is typed (the
 * group's name, before it is deleted). A refusal is shown in the dialog.
 * What was confirmed is sent once, however often the button is pressed,
 * also as the dialog fades.
 * Loaded when first asked.
 */
import { createSignal, createUniqueId, flush, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { Prompt } from '../ui/dialog';
import { confirmsName } from './model';

export function Confirm(props: {
    title: string;
    text: string;
    confirm: string;
    /** The button that gives up, where "Cancel" would read as what is asked about. */
    keep?: string;
    danger?: boolean;
    typed?: { label: string; value: string };
    opener: HTMLElement | null;
    onConfirm: () => Promise<unknown>;
    onClosed: () => void;
}): JSX.Element {
    const [open, setOpen] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [typed, setTyped] = createSignal('');
    const id = createUniqueId();
    const ready = () => !props.typed || confirmsName(typed(), props.typed.value);
    const run = async () => {
        if (busy() || !open() || !ready()) return;
        setBusy(true);
        // Known to a press that comes before the page has drawn this one.
        flush();
        setError(null);
        try {
            await props.onConfirm();
            setOpen(false);
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <Prompt
            open={open()}
            title={props.title}
            description={props.text}
            closeLabel={t('web.close')}
            initialFocus={props.typed ? undefined : '[data-ui="confirm-cancel"]'}
            finalFocus={props.opener}
            onDismiss={() => setOpen(false)}
            onSettled={(isOpen) => isOpen || props.onClosed()}
        >
            <form
                class="stack"
                data-ui="group-confirm"
                onSubmit={(e) => {
                    e.preventDefault();
                    void run();
                }}
            >
                <Show when={props.typed}>
                    {(want) => (
                        <div class="ui-field">
                            <label class="ui-label" for={id}>
                                {want().label}
                            </label>
                            <input class="ui-input" id={id} data-ui="confirm-typed" autocomplete="off" onInput={(e) => setTyped(e.currentTarget.value)} />
                        </div>
                    )}
                </Show>
                <Show when={error()}>
                    <p class="form-error" role="alert" data-ui="confirm-error">
                        {problemText(error())}
                    </p>
                </Show>
                <div class="actions">
                    <button type="button" class="button" data-ui="confirm-cancel" onClick={() => setOpen(false)}>
                        {props.keep ?? t('web.cancel')}
                    </button>
                    <button type="submit" class={`button ${props.danger ? 'danger' : 'primary'}`} data-ui="confirm-ok" aria-disabled={busy() || !ready() ? 'true' : undefined}>
                        {props.confirm}
                    </button>
                </div>
            </form>
        </Prompt>
    );
}
