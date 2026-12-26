/**
 * A page this app doesn't answer for members yet (docs/web-member.md, "The
 * gate"). With another client (`[web] neo_url`) the member goes there, at
 * the same path, query and fragment; the server sends a first load there
 * itself, so this is for addresses reached inside the app. Without one, a
 * page the site has says it isn't here yet, an address with no page (or a
 * page about something that isn't there) is the not-found page, and one that
 * can't be asked about says why, with a way to ask again.
 *
 * Only the operator's address and this page's own path make the address
 * (app/gate.ts): nothing a link carries can name another site.
 */
import { createEffect, createSignal, flush, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type ResolvedPage } from '../app/api';
import { gate, rendered, takePage } from '../app/embedded';
import { answers, elsewhere } from '../app/gate';
import { t } from '../app/i18n';
import { useLocation } from '../app/router';
import { nobodyThere } from '../blocks/refused';
import { NotFound } from '../pages/not-found';
import { Wait } from '../ui/wait';
import { Failure, whyNot } from './failure';
import { ownScreen } from './model';
import { arrive, drawsLater, landed, READY_MS } from './morph';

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

/** What was found at `path`: a page of the site (`missing` when what it is about isn't there), or why it couldn't be asked. */
type Found = { path: string; missing?: boolean; error?: unknown };

/**
 * What is at this address, which nobody else answers: the document came with its page, or the layout is asked. The
 * address being left stays drawn until then, as in the member's page, and is drawn over as a view transition.
 */
function Here(): JSX.Element {
    const location = useLocation();
    const [found, setFound] = createSignal<Found | null>(null);
    /** Each address asked for, and each way back to the one shown, is a turn: an answer of one gone by draws nothing. */
    let turn = 0;
    const put = (next: Found | null) => {
        setFound(next);
        flush();
        landed();
    };
    const draw = (next: Found, mine: number) => arrive(Promise.resolve(), () => mine === turn && put(next));
    const show = (path: string) => {
        const mine = ++turn;
        const is = (page: ResolvedPage | undefined): Found => ({ path, missing: !!page && nobodyThere(page) });
        const held = takePage(path, true);
        // Guests' HTML too, which a browser or a CDN may have kept from before the sign-in.
        if (held || rendered(path)) return draw(is(held), mine);
        if (found())
            setTimeout(() => {
                if (mine === turn && found()?.path !== path) put(null);
            }, READY_MS);
        get<ResolvedPage>(`/layout/resolve?platform=web&path=${encodeURIComponent(path)}`).then(
            (page) => mine === turn && draw(is(page), mine),
            (error: unknown) => mine === turn && draw({ path, error: whyNot(error) }, mine),
        );
    };
    createEffect(
        () => location.pathname,
        (path) => {
            if (found()?.path !== path) return show(path);
            // Back on the address shown before the one asked for came: that one is dropped.
            turn++;
            landed();
        },
    );
    // An address this draws too is drawn once the layout has said what is there: a move to it starts its transition then.
    onCleanup(
        drawsLater((at) => {
            const path = at.split('?')[0]!;
            return path !== found()?.path && !ownScreen(path) && !answers(gate()?.member_routes ?? [], path);
        }),
    );
    onCleanup(() => void turn++);
    return (
        <Show when={found()} keyed fallback={<Wait class="page narrow" />}>
            {(at) => (
                <Show
                    when={at.error === undefined}
                    fallback={
                        <Failure
                            error={at.error}
                            retry={() => {
                                setFound(null);
                                show(at.path);
                            }}
                        />
                    }
                >
                    <Show when={at.missing} fallback={<NotFound mark="…" ui="not-here-yet" title={t('web.not_here.title')} text={t('web.not_here.text')} />}>
                        <NotFound />
                    </Show>
                </Show>
            )}
        </Show>
    );
}
