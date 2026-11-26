/**
 * The media viewer: an item's pictures one at a time, large, in the
 * browser's own modal dialog (focus kept inside, the page behind inert,
 * Escape closes, focus back on the picture that opened it), with Previous
 * and Next as buttons and as the arrow keys, which follow the page's
 * direction. A lazy chunk, loaded when a picture is first opened.
 */
import { createSignal, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { mediaUrl, type Media } from './model';

export function Viewer(props: { media: Media[]; start: number; alt: string; onClose: () => void; leave?: (close: () => void, at: number) => void }): JSX.Element {
    const [at, setAt] = createSignal(Math.min(Math.max(props.start, 0), props.media.length - 1));
    let dialog: HTMLDialogElement | undefined;
    /** Closes it, through `leave` when the page animates it (the picture goes back into its place). */
    const close = () => (props.leave ? props.leave(() => dialog?.close(), at()) : dialog?.close());
    const many = () => props.media.length > 1;
    const step = (by: number) => setAt((i) => (i + by + props.media.length) % props.media.length);
    const m = () => props.media[at()];
    const where = () => t('web.media.nth', { n: at() + 1, of: props.media.length });
    onSettled(() => {
        if (dialog && !dialog.open) dialog.showModal();
    });
    const key = (e: KeyboardEvent) => {
        if (!many()) return;
        const rtl = document.documentElement.dir === 'rtl';
        if (e.key === 'ArrowRight') step(rtl ? -1 : 1);
        else if (e.key === 'ArrowLeft') step(rtl ? 1 : -1);
        else if (e.key === 'Home') setAt(0);
        else if (e.key === 'End') setAt(props.media.length - 1);
        else return;
        e.preventDefault();
    };
    return (
        <dialog
            class="viewer"
            data-ui="media-viewer"
            aria-label={t('web.media.viewer')}
            ref={(el) => (dialog = el)}
            onClose={() => props.onClose()}
            // Escape: closed by `close`, so it can animate; the browser closes it the same way otherwise.
            onCancel={(e) => {
                e.preventDefault();
                close();
            }}
            onKeyDown={key}
            // A press on the backdrop, which is the dialog itself around its content.
            onClick={(e) => e.target === dialog && close()}
        >
            <div class="viewer-bar">
                <p class="viewer-where" role="status" aria-live="polite" data-ui="viewer-where">
                    {many() ? where() : t('web.media.one')}
                </p>
                <a class="button small" href={m().download_url} download={m().original_name}>
                    {t('web.media.download')}
                </a>
                <button type="button" class="button small" data-ui="viewer-close" autofocus onClick={close}>
                    {t('web.close')}
                </button>
            </div>
            <div class="viewer-stage">
                <Show when={many()}>
                    <button type="button" class="button viewer-step" data-ui="viewer-previous" onClick={() => step(-1)}>
                        {t('web.media.previous')}
                    </button>
                </Show>
                <img src={mediaUrl(m(), 'large')} alt={props.alt || where()} width={m().width ?? undefined} height={m().height ?? undefined} />
                <Show when={many()}>
                    <button type="button" class="button viewer-step" data-ui="viewer-next" onClick={() => step(1)}>
                        {t('web.media.next')}
                    </button>
                </Show>
            </div>
        </dialog>
    );
}
