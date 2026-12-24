/**
 * The picture and the cover in a profile's header, changed where the rest of it is: in its own editor (edit.tsx), and in
 * a group's settings, for its admins (groups/settings.tsx). Each is changed at once, not with Save: an upload
 * (compose/upload.ts) made the profile's with `PUT /profiles/{id}/avatar|cover`, or taken off with `DELETE`. A cover is
 * placed in its frame before it is sent (compose/crop.tsx); giving that up keeps the one there was.
 */
import { createSignal, createUniqueId, onCleanup, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { notify } from '../app/notify';
import { can } from '../app/session';
import { coverCrop } from '../compose/crop';
import { upload } from '../compose/upload';
import { refusalWords } from '../social/words';
import * as api from './api';
import './profiles.css';

type Pictured = Pick<api.Profile, 'id' | 'avatar' | 'cover'>;

/** The picture and the cover: each replaced or taken off at once, as una-rs answers. */
export function Pictures(props: { of: Pictured; onAnswer: (p: api.Profile) => void }): JSX.Element {
    return (
        <div class="profile-pictures" data-ui="profile-pictures">
            <Picture which="avatar" of={props.of} onAnswer={props.onAnswer} />
            <Picture which="cover" of={props.of} onAnswer={props.onAnswer} />
        </div>
    );
}

function Picture(props: { which: 'avatar' | 'cover'; of: Pictured; onAnswer: (p: api.Profile) => void }): JSX.Element {
    const [progress, setProgress] = createSignal<number | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    let input: HTMLInputElement | undefined;
    let stop: (() => void) | null = null;
    onCleanup(() => stop?.());
    const id = createUniqueId();
    const path = () => props.of[props.which];
    const busy = () => progress() !== null;
    const noUpload = () => (can('media.upload') ? undefined : t('problem.permission_denied'));
    const crop = props.which === 'cover' ? coverCrop() : null;

    const take = async (chosen: File) => {
        setError(null);
        const file = crop ? await crop.ask(chosen, document.getElementById(`${id}-pick`)) : chosen;
        if (!file) return;
        setProgress(0);
        try {
            const sending = upload(file, setProgress);
            stop = sending.abort;
            const media = await sending.done;
            props.onAnswer(await api.setPicture(props.of.id, props.which, media.id));
            notify({ title: t(`web.profile.picture.set.${props.which}`), kind: 'success' });
        } catch (e) {
            setError(e);
        } finally {
            stop = null;
            setProgress(null);
        }
    };
    const remove = async () => {
        if (busy()) return;
        setError(null);
        setProgress(0);
        try {
            props.onAnswer(await api.clearPicture(props.of.id, props.which));
            notify({ title: t(`web.profile.picture.removed.${props.which}`), kind: 'success' });
            queueMicrotask(() => document.getElementById(`${id}-pick`)?.focus());
        } catch (e) {
            setError(e);
        } finally {
            setProgress(null);
        }
    };
    onSettled(() => {
        input?.addEventListener('change', () => {
            const file = input?.files?.[0];
            if (input) input.value = '';
            if (file) void take(file);
        });
    });

    return (
        <div class={`profile-picture profile-picture-${props.which}`} data-ui={`profile-${props.which}`} role="group" aria-labelledby={`${id}-name`}>
            <span class="ui-label" id={`${id}-name`}>
                {t(`web.profile.picture.${props.which}`)}
            </span>
            <span class="profile-picture-shown" aria-hidden="true">
                <Show when={path()}>
                    <img src={`${path()}?size=${props.which === 'avatar' ? 'thumb' : 'medium'}`} alt="" />
                </Show>
            </span>
            <span class="profile-picture-actions">
                <input ref={(el: HTMLInputElement) => (input = el)} class="visually-hidden" type="file" accept="image/*" tabindex="-1" aria-hidden="true" data-ui={`profile-${props.which}-file`} />
                <button type="button" class="button small" id={`${id}-pick`} data-ui={`profile-${props.which}-pick`} aria-disabled={busy() || noUpload() ? 'true' : undefined} title={noUpload()} onClick={() => busy() || noUpload() || input?.click()}>
                    {path() ? t('web.profile.picture.replace') : t('web.profile.picture.choose')}
                </button>
                <Show when={path() && !busy()}>
                    <button type="button" class="button small" data-ui={`profile-${props.which}-remove`} onClick={() => void remove()}>
                        {t('web.profile.picture.remove')}
                    </button>
                </Show>
                <Show when={busy()}>
                    <span class="muted" role="status" data-ui={`profile-${props.which}-progress`}>
                        {t('web.profile.picture.sending', { percent: Math.round((progress() ?? 0) * 100) })}
                    </span>
                </Show>
            </span>
            <Show when={error() && refusalWords(error())}>
                {(words) => (
                    <span class="field-error" role="alert" data-ui={`profile-${props.which}-error`}>
                        {words()}
                    </span>
                )}
            </Show>
            {crop?.Dialog()}
        </div>
    );
}
