/**
 * A page this app doesn't answer for members yet (docs/web-member.md, "The
 * gate"). With another client (`[web] neo_url`) the member goes there, at
 * the same path, query and fragment; the server sends a first load there
 * itself, so this is for addresses reached inside the app. Without one the
 * page says it isn't here yet; the member's page (page.tsx) says so once it
 * knows that the site has a page there.
 *
 * Only the operator's address and this page's own path make the address
 * (app/gate.ts): nothing a link carries can name another site.
 */
import { createEffect, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { elsewhere } from '../app/gate';
import { t } from '../app/i18n';
import { useLocation } from '../app/router';
import { NotFound } from '../pages/not-found';
import { Wait } from '../ui/wait';

export function Elsewhere(props: { neoUrl: string }): JSX.Element {
    const location = useLocation();
    const to = () => elsewhere(props.neoUrl, location);
    createEffect(to, (address) => {
        // `replace`: Back from the other client returns to the page before, not to this one, which would send it away again.
        if (address) window.location.replace(address);
    });
    return (
        <Show when={to()} fallback={<NotHereYet />}>
            <Wait class="page narrow" ui="member-elsewhere" />
        </Show>
    );
}

/** The site has a page here, which this app doesn't draw yet. */
export const NotHereYet = (): JSX.Element => <NotFound mark="…" ui="not-here-yet" title={t('web.not_here.title')} text={t('web.not_here.text')} />;
