/**
 * The picture and the cover in a profile's header, changed where the rest of it is: in its own editor (edit.tsx), and in
 * a group's settings, for its admins (groups/settings.tsx). Each is changed at once, not with Save (change-picture.ts).
 * A cover that is there is changed on it too (cover-button.tsx).
 */
import { createUniqueId, onSettled, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { can, mayShow } from '../app/session';
import { refusalWords } from '../social/words';
import type * as api from './api';
import { changePicture, type Changed } from './change-picture';
import './profiles.css';

type Pictured = Pick<api.Profile, 'id' | 'avatar' | 'cover'> & { status?: string };

/** The picture and the cover: each replaced or taken off at once, as una-rs answers. */
export function Pictures(props: { of: Pictured; onAnswer: (now: Changed) => void }): JSX.Element {
    return (
        <div class="profile-pictures" data-ui="profile-pictures">
            <Picture which="avatar" of={props.of} onAnswer={props.onAnswer} />
            <Picture which="cover" of={props.of} onAnswer={props.onAnswer} />
        </div>
    );
}

function Picture(props: { which: 'avatar' | 'cover'; of: Pictured; onAnswer: (now: Changed) => void }): JSX.Element {
    let input: HTMLInputElement | undefined;
    const id = createUniqueId();
    const path = () => props.of[props.which];
    const noUpload = () => (!mayShow(props.of) ? t('problem.account_suspended') : can('media.upload') ? undefined : t('problem.permission_denied'));
    const pick = () => document.getElementById(`${id}-pick`);
    const { busy, progress, error, take, remove, Dialog } = changePicture(props.which, { of: () => props.of.id, opener: pick, onAnswer: (now) => props.onAnswer(now) });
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
                    <button type="button" class="button small" data-ui={`profile-${props.which}-remove`} onClick={() => void remove().then(() => path() || pick()?.focus())}>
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
            {Dialog()}
        </div>
    );
}
