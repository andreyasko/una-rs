/**
 * Change cover: a button on the cover in a page's header (member/page-header.tsx), for those who may change it: a
 * profile's owner (profiles/header.tsx) and a group's admins (groups/header.tsx). It changes the cover as the editor and
 * the settings do (change-picture.ts). A page with no cover has no band to put it on: its first is chosen there.
 */
import { createEffect, createSignal, flush, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { can } from '../app/session';
import type { Subject } from '../blocks/subject';
import { Icon } from '../frame/icon';
import { refusalWords } from '../social/words';
import { changePicture, type Changed } from './change-picture';

export type CoverPage = {
    /** The page read again after a change made on it, and drawn (member/page.tsx, `reread`). */
    changed: () => Promise<void>;
    /** Draws a newer copy of the page that came while a cover was being changed, and was held back for it (member/page.tsx, `freed`). */
    catchUp: (then?: () => void) => void;
};

/**
 * What a header needs for it: the button, for its subject, and the place of the crop dialog, outside the cover, which is
 * hidden once the page is scrolled. While a cover is being changed (`data-changing`), from the press on, the page isn't
 * drawn anew, which would take the input the browser's own picker answers, the dialog or the upload with it.
 */
export function coverButton(on: { of: () => string; may: () => boolean; onAnswer: (now: Changed) => void } & CoverPage): { onCover: NonNullable<Subject['onCover']>; Dialog: () => JSX.Element } {
    let button: HTMLButtonElement | undefined;
    /** The browser's own picker is open. */
    const [picking, setPicking] = createSignal(false);
    /** The page as it is by now, drawn: read again when the cover `changed` on it. One drawn anew has a button of its own, and focus goes to that, unless it went elsewhere. */
    const over = (changed: boolean) => {
        const held = document.activeElement === button;
        const back = () => {
            if (held && document.activeElement === document.body) document.querySelector<HTMLElement>('[data-ui="cover-change"]')?.focus({ preventScroll: true });
        };
        if (changed) on.changed().then(back, () => on.catchUp(back));
        else on.catchUp(back);
    };
    const { busy, open, progress, error, take, Dialog } = changePicture('cover', {
        of: on.of,
        opener: () => button ?? null,
        onAnswer: on.onAnswer,
        onDone: over,
    });
    // There is no room on a picture for what went wrong.
    createEffect(error, (e) => {
        const words = e ? refusalWords(e) : null;
        if (words) notify({ title: words, kind: 'error' });
    });

    function Change(): JSX.Element {
        let input: HTMLInputElement | undefined;
        onSettled(() => {
            input?.addEventListener('change', () => {
                const file = input?.files?.[0];
                if (input) input.value = '';
                setPicking(false);
                if (file) void take(file);
            });
            input?.addEventListener('cancel', () => {
                setPicking(false);
                flush();
                over(false);
            });
        });
        const pick = () => {
            if (busy()) return;
            setPicking(true);
            input?.click();
        };
        return (
            <span class="page-cover-act">
                <input ref={(el: HTMLInputElement) => (input = el)} class="visually-hidden" type="file" accept="image/*" tabindex="-1" aria-hidden="true" data-ui="cover-change-file" />
                <button ref={(el: HTMLButtonElement) => (button = el)} type="button" class="button small pill" data-ui="cover-change" data-changing={picking() || open() ? '' : undefined} aria-disabled={busy() ? 'true' : undefined} onClick={pick}>
                    <Icon name="camera" />
                    {busy() ? t('web.profile.picture.sending', { percent: Math.round((progress() ?? 0) * 100) }) : t('web.profile.cover.change')}
                </button>
            </span>
        );
    }

    return {
        onCover: () => (
            <Show when={on.may() && can('media.upload')}>
                <Change />
            </Show>
        ),
        Dialog,
    };
}
