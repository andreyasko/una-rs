/**
 * Changing a profile's or a group's picture or cover, at once: an upload (compose/upload.ts) made its own with
 * `PUT /profiles/{id}/avatar|cover`, or taken off with `DELETE`. A cover is placed in its frame before it is sent
 * (compose/crop.tsx); giving that up keeps the one there was. Drawn by the editor's and the settings' pickers
 * (pictures.tsx) and by the button on a cover (cover-button.tsx).
 *
 * What changed is shown in a crossfade (docs/web-transitions.md), the new picture loaded first, so that it doesn't fade
 * to an empty band.
 */
import { createSignal, flush, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { pause } from '../app/boot';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { swap } from '../app/transition';
import { coverCrop } from '../compose/crop';
import { upload } from '../compose/upload';
import * as api from './api';

export type Which = 'avatar' | 'cover';

/** The picture changed, as una-rs answered it: only that one, since the other may have been changed meanwhile. */
export type Changed = Partial<Pick<api.Profile, Which>>;

/** The newest answer for each profile's picture and cover: one that waited for its picture mustn't undo a later one. */
const newest = new Map<string, number>();

/** How long a new picture may take to load before it is shown as it comes. */
const LOADED_MS = 2000;

/** The size a page's header shows each at. */
const SHOWN = { avatar: 'medium', cover: 'large' } as const;

function loaded(src: string): Promise<unknown> {
    const image = new Image();
    image.src = src;
    return Promise.race([image.decode().catch(() => {}), pause(LOADED_MS)]);
}

export type ChangePicture = {
    /** How much of an upload has gone, 0 to 1; null while nothing is being changed. */
    progress: () => number | null;
    busy: () => boolean;
    /** From the picture chosen to the end of it, its frame included. */
    open: () => boolean;
    error: () => unknown;
    take: (chosen: File) => Promise<void>;
    remove: () => Promise<void>;
    /** The crop dialog's place: drawn once by whoever changes a cover. */
    Dialog: () => JSX.Element;
};

/** `onAnswer` shows what una-rs answered; `onDone`, when a chosen picture is dealt with, says whether it changed. */
export function changePicture(which: Which, on: { of: () => string; opener: () => HTMLElement | null; onAnswer: (now: Changed) => void; onDone?: (changed: boolean) => void }): ChangePicture {
    const [progress, setProgress] = createSignal<number | null>(null);
    const [open, setOpen] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    let stop: (() => void) | null = null;
    let gone = false;
    // Between presses `progress` is read before Solid's next flush: a second one mustn't pass for the first.
    let running = false;
    onCleanup(() => {
        gone = true;
        stop?.();
    });
    const crop = which === 'cover' ? coverCrop() : null;

    /** One change at a time: `write` makes it, and what una-rs answered is shown. Whether it was made. */
    const change = async (write: () => Promise<api.Profile>, done: string): Promise<boolean> => {
        if (running) return false;
        running = true;
        setError(null);
        setProgress(0);
        try {
            const answer = await write();
            const key = `${answer.id}:${which}`;
            const mine = (newest.get(key) ?? 0) + 1;
            newest.set(key, mine);
            const src = answer[which];
            const show = () => {
                if (newest.get(key) === mine) on.onAnswer(which === 'avatar' ? { avatar: answer.avatar } : { cover: answer.cover });
            };
            if (src && !gone) await loaded(`${src}?size=${SHOWN[which]}`);
            // With the page left meanwhile there is nothing to fade, but what this tab holds is told.
            if (gone) show();
            else await swap(show, 'same');
            notify({ title: t(done), kind: 'success' });
            return true;
        } catch (e) {
            setError(e);
            return false;
        } finally {
            stop = null;
            running = false;
            setProgress(null);
        }
    };

    return {
        progress,
        busy: () => progress() !== null,
        open,
        error,
        take: async (chosen) => {
            setError(null);
            setOpen(true);
            let changed = false;
            try {
                const file = crop ? await crop.ask(chosen, on.opener()) : chosen;
                if (!file) return;
                changed = await change(async () => {
                    const sending = upload(file, setProgress);
                    stop = sending.abort;
                    const media = await sending.done;
                    return api.setPicture(on.of(), which, media.id);
                }, `web.profile.picture.set.${which}`);
            } finally {
                setOpen(false);
                flush();
                if (!gone) on.onDone?.(changed);
            }
        },
        remove: async () => {
            await change(() => api.clearPicture(on.of(), which), `web.profile.picture.removed.${which}`);
        },
        Dialog: () => crop?.Dialog() ?? null,
    };
}
