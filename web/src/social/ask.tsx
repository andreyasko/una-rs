/**
 * The two questions the bar's menu asks before it writes: "Delete this?",
 * which can't be undone, and the report, with its reason (una-rs's
 * `ReportReason`) and a note for the moderators. The report is also a
 * profile's and a group's (`subject`). Both are the dialog
 * wrapper's `Prompt`: Escape, the close icon and Cancel give up, a press
 * outside does nothing, and focus goes back to the menu's button, or, when
 * the thing was deleted and its button with it, to where the caller says.
 * Loaded when first asked.
 */
import { createSignal, createUniqueId, For, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { Prompt } from '../ui/dialog';
import * as api from './api';
import { fieldWords, refusalWords } from './words';

export function Ask(props: {
    kind: 'delete' | 'report';
    what: 'item' | 'comment' | 'poll' | 'message';
    id: string;
    /** A report of something other than an item or a comment: a profile, a group (`reportSubject`). */
    subject?: api.Subject;
    remove?: () => Promise<unknown>;
    opener: HTMLElement | null;
    onClosed: () => void;
    onRemoved?: () => void;
    /** Where focus goes when the thing was removed and its opener with it; the dialog gives it there itself, so
     * nothing has to take it back from the opener's empty place afterwards. */
    removedFocus?: () => HTMLElement | null | undefined;
}): JSX.Element {
    const [open, setOpen] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const noteId = createUniqueId();
    const [removed, setRemoved] = createSignal(false);

    const run = async (write: () => Promise<unknown>, done: string, before?: () => void) => {
        if (busy()) return false;
        setBusy(true);
        setError(null);
        try {
            await write();
            notify({ title: done, kind: 'success' });
            before?.();
            setOpen(false);
            return true;
        } catch (e) {
            setError(e);
            return false;
        } finally {
            setBusy(false);
        }
    };
    const remove = async () => {
        if (!props.remove) return;
        await run(props.remove, t(`web.social.deleted.${props.what}`), () => setRemoved(true));
    };
    const report = (e: SubmitEvent) => {
        e.preventDefault();
        const form = new FormData(e.currentTarget as HTMLFormElement);
        const reason = String(form.get('reason') ?? '') as api.ReportReason;
        const note = String(form.get('note') ?? '').trim();
        const subject = props.subject;
        void run(() => (subject ? api.reportSubject(subject, reason, note) : api.report(props.id, reason, note)), t('web.report.sent'));
    };
    const settled = (isOpen: boolean) => {
        if (isOpen) return;
        props.onClosed();
        if (removed()) props.onRemoved?.();
    };
    const problem = () => (error() ? refusalWords(error(), 'note') : '');

    return (
        <Show
            when={props.kind === 'delete'}
            fallback={
                <Prompt open={open()} title={t('web.report.title')} description={t('web.report.text')} closeLabel={t('web.close')} finalFocus={props.opener} onDismiss={() => setOpen(false)} onSettled={settled}>
                    <form class="stack" data-ui="report-form" onSubmit={report}>
                        <fieldset class="social-reasons">
                            <legend class="ui-label">{t('web.report.reason')}</legend>
                            <For each={api.REPORT_REASONS}>
                                {(reason) => (
                                    <label class="social-reason">
                                        <input type="radio" name="reason" value={reason} checked={reason === api.REPORT_REASONS[0]} required />
                                        <span>{t(`web.report.reason.${reason}`)}</span>
                                    </label>
                                )}
                            </For>
                        </fieldset>
                        <div class="ui-field">
                            <label class="ui-label" for={noteId}>
                                {t('web.report.note')}
                            </label>
                            <textarea class="ui-input" id={noteId} name="note" rows="3" maxlength="1000" aria-invalid={fieldWords(error(), 'note') ? 'true' : undefined} aria-describedby={fieldWords(error(), 'note') ? `${noteId}-error` : undefined} />
                            <Show when={fieldWords(error(), 'note')}>
                                {(words) => (
                                    <span class="field-error" id={`${noteId}-error`} data-ui="field-error">
                                        {words()}
                                    </span>
                                )}
                            </Show>
                        </div>
                        <Show when={problem()}>
                            {(words) => (
                                <p class="form-error" role="alert" data-ui="report-error">
                                    {words()}
                                </p>
                            )}
                        </Show>
                        <div class="actions">
                            <button type="button" class="button" onClick={() => setOpen(false)}>
                                {t('web.cancel')}
                            </button>
                            <button type="submit" class="button primary" data-ui="report-submit" aria-disabled={busy() ? 'true' : undefined}>
                                {t('web.report.submit')}
                            </button>
                        </div>
                    </form>
                </Prompt>
            }
        >
            <Prompt
                open={open()}
                title={t(`web.social.delete.${props.what}`)}
                description={t('web.social.delete.text')}
                closeLabel={t('web.close')}
                initialFocus='[data-ui="delete-cancel"]'
                finalFocus={(removed() && props.removedFocus?.()) || props.opener}
                onDismiss={() => setOpen(false)}
                onSettled={settled}
            >
                <div class="stack" data-ui="delete-form">
                    <Show when={problem()}>
                        {(words) => (
                            <p class="form-error" role="alert" data-ui="delete-error">
                                {words()}
                            </p>
                        )}
                    </Show>
                    <div class="actions">
                        <button type="button" class="button" data-ui="delete-cancel" onClick={() => setOpen(false)}>
                            {t('web.cancel')}
                        </button>
                        <button type="button" class="button danger" data-ui="delete-confirm" aria-disabled={busy() ? 'true' : undefined} onClick={() => void remove()}>
                            {t('web.social.delete')}
                        </button>
                    </div>
                </div>
            </Prompt>
        </Show>
    );
}
