/**
 * A chosen cover, placed in its frame before it is uploaded: a profile's and a group's (profiles/pictures.tsx), a
 * post's and an event's (forms/form.tsx) and a page's in Studio (studio/sections.tsx). The dialog (crop-dialog.tsx)
 * is loaded when a picture is chosen.
 *
 * `ask` answers the part that was kept, as a file to upload, or null when the person gave up: what was there stays. A
 * file this browser can't read as a picture is answered as it is, for una-rs to say what is wrong with it, and so is an
 * SVG, which una-rs doesn't take: drawn, a small one would become a blurred cover instead.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { failed, pressed } from '../app/chunks';

const code = pressed(() => import('./crop-dialog'));

type Asked = { file: File; picture: HTMLImageElement; opener: HTMLElement | null; answer: (file: File | null) => void; closed: () => void };

export type CoverCrop = {
    ask: (file: File, opener?: HTMLElement | null) => Promise<File | null>;
    /** The dialog's place: drawn once by whoever asks. */
    Dialog: () => JSX.Element;
};

export function coverCrop(): CoverCrop {
    const [asked, setAsked] = createSignal<Asked | null>(null);
    let turn = 0;
    let giveUp: (() => void) | null = null;
    onCleanup(() => {
        turn++;
        giveUp?.();
    });

    const ask = async (file: File, opener: HTMLElement | null = null): Promise<File | null> => {
        const mine = ++turn;
        const picture = new Image();
        picture.src = URL.createObjectURL(file);
        const release = () => URL.revokeObjectURL(picture.src);
        const read = file.type === 'image/svg+xml' ? Promise.resolve(false) : picture.decode().then(
            () => picture.naturalWidth > 0 && picture.naturalHeight > 0,
            () => false,
        );
        try {
            await code.get();
        } catch {
            release();
            failed();
            return null;
        }
        const readable = await read;
        if (mine !== turn || !readable) {
            release();
            return mine === turn ? file : null;
        }
        return new Promise((resolve) => {
            giveUp = () => {
                giveUp = null;
                release();
                resolve(null);
            };
            setAsked({ file, picture, opener, answer: resolve, closed: () => (giveUp?.(), setAsked(null)) });
        });
    };

    return {
        ask,
        Dialog: () => (
            <Show when={asked()}>
                {(a) => {
                    const { CropDialog } = code.mod()!;
                    return <CropDialog {...a()} />;
                }}
            </Show>
        ),
    };
}
