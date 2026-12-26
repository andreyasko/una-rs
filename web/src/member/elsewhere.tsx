/**
 * A page this app doesn't answer for members yet (docs/web-member.md, "The
 * gate"). With another client (`[web] neo_url`) the member goes there, at
 * the same path, query and fragment; the server sends a first load there
 * itself, so this is for addresses reached inside the app. Without one, a
 * page the site has says it isn't here yet, and an address with no page is
 * the not-found page.
 *
 * Only the operator's address and this page's own path make the address
 * (app/gate.ts): nothing a link carries can name another site.
 */
import { createEffect, createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, Problem, type ResolvedPage } from '../app/api';
import { rendered, takePage } from '../app/embedded';
import { elsewhere } from '../app/gate';
import { t } from '../app/i18n';
import { fromServer, useLocation } from '../app/router';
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
        <Show when={to()} fallback={<Here />}>
            <Wait class="page narrow" ui="member-elsewhere" />
        </Show>
    );
}

/** What is at this address, which nobody else answers: the document came with its page, or the layout is asked. */
function Here(): JSX.Element {
    const location = useLocation();
    const [found, setFound] = createSignal<{ path: string; page: boolean } | null>(null);
    createEffect(
        () => location.pathname,
        (path) => {
            // Guests' HTML too, which a browser or a CDN may have kept from before the sign-in.
            if (rendered(path) || takePage(path, true)) {
                setFound({ path, page: true });
                return;
            }
            get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(path)}`).then(
                () => setFound({ path, page: true }),
                (e: unknown) => setFound({ path, page: !(e instanceof Problem && e.status === 404) }),
            );
        },
    );
    const at = () => (found()?.path === location.pathname ? found() : null);
    return (
        <Show when={at()} fallback={<Wait class="page narrow" />}>
            <Show when={!at()?.page} fallback={<NotFound mark="…" ui="not-here-yet" title={t('web.not_here.title')} text={t('web.not_here.text')} />}>
                <Nothing />
            </Show>
        </Show>
    );
}

/** Reached in the page, it may be an address the server answers itself (a redirect, a file): that is loaded instead. */
const Nothing = (): JSX.Element => (fromServer() ? <Wait class="page narrow" /> : <NotFound />);
