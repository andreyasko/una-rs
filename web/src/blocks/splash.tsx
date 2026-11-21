/** The `splash` block, the twin of crates/una-web/templates/blocks/splash.html: the guest splash's words and its ways in. */
import { Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { Frame, type BlockProps } from './parts';
import { t } from '../app/i18n';

export function Splash(props: BlockProps): JSX.Element {
    const d = () => props.block.data as Schemas['Splash'];
    return (
        <Frame block={props.block} renderer="splash">
            <div class="splash" data-ui="guest-home">
                <h1>{d().title}</h1>
                <Show when={d().slogan}>
                    <p class="lead">{d().slogan}</p>
                </Show>
                <Show when={d().sign_in || d().sign_up}>
                    <p class="actions">
                        <Show when={d().sign_in}>
                            <a class="button primary" href="/sign-in">
                                {t('menu.sign_in')}
                            </a>
                        </Show>
                        <Show when={d().sign_up}>
                            <a class="button" href="/sign-up">
                                {t('menu.sign_up')}
                            </a>
                        </Show>
                    </p>
                </Show>
            </div>
        </Frame>
    );
}
