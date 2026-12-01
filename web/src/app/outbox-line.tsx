/**
 * The outbox's calm line at the foot of the window (docs/web-offline.md, "The outbox"): what the member made that
 * isn't sent yet and has no place of its own to say so, fixed over the page as the offline line is, so neither its
 * coming nor its going moves anything. It says:
 *
 * - after the session ended (`401`), that the changes will be sent once they sign in again;
 * - offline, how many changes will be sent once the network is back;
 * - a reaction, a follow or notifications marked read that the server refused (with its words), that may not have
 *   been sent, or that a week went by without: with Discard, and Send again where it may go again;
 * - any change made void, as what it was about is gone (a tombstone came first): with Discard.
 *
 * Online, with nothing waiting, it isn't there. Loaded by app/outbox.ts the first time there is something to say.
 */
import { Show } from 'solid-js';
import { render } from '@solidjs/web';
import { Problem } from './api';
import { t } from './i18n';
import { dismiss, entries, retry, unsent, waiting, type Entry } from './outbox';
import { problemText } from './problems';
import './offline.css';

/** Kinds that are drawn where they were made; the rest are this line's to speak of. */
const PLACED = new Set(['post', 'comment', 'message']);

function words(e: Entry): string {
    if (e.state === 'refused') return t('web.outbox.line.refused', { reason: problemText(new Problem(e.status ?? 0, e.code ?? 'internal')) });
    if (e.state === 'void') return t('web.outbox.line.void');
    return e.state === 'unsure' ? t('web.outbox.line.unsure') : t('web.outbox.line.expired');
}

let mounted = false;
export function mount() {
    if (mounted) return;
    mounted = true;
    const host = document.createElement('div');
    document.body.append(host);
    // A void write (what it was about is gone) is spoken of here whatever its kind: the page it was made on (an
    // item's thread, a conversation) says it is no longer there, and draws it no more.
    const stuck = () => entries().find((e) => e.state === 'void' || (!PLACED.has(e.kind) && (e.state === 'refused' || e.state === 'unsure' || e.state === 'expired')));
    const count = () => unsent(entries()).length;
    const said = (): string | null => {
        if (count() === 0) return null;
        if (waiting() === 'sign_in') return t('web.outbox.line.sign_in', { count: count() });
        if (waiting() === 'offline') return t('web.outbox.line.offline', { count: count() });
        return null;
    };
    // Where it is drawn it stays: above the offline line if that holds the foot as it comes (offline.css), so the
    // offline line going as the network comes back moves nothing, whichever of the two goes first.
    const Line = () => {
        const above = !!document.querySelector('.offline-mark:not([data-above])');
        return (
            <div class="offline-mark outbox-mark" role="status" data-ui="outbox-mark" data-state={stuck() ? stuck()!.state : (waiting() ?? '')} data-above={above ? '' : undefined}>
                <span>{stuck() ? words(stuck()!) : said()}</span>
                <Show when={stuck()}>
                    {(e) => (
                        <span class="outbox-mark-actions">
                            <Show when={e().state !== 'refused' && e().state !== 'void'}>
                                <button type="button" class="button small ghost" data-ui="outbox-resend" onClick={() => retry(e().key)}>
                                    {t('web.outbox.send_again')}
                                </button>
                            </Show>
                            <button type="button" class="button small ghost" data-ui="outbox-discard" onClick={() => dismiss(e().key)}>
                                {t('web.compose.discard')}
                            </button>
                        </span>
                    )}
                </Show>
            </div>
        );
    };
    render(
        () => (
            <Show when={stuck() ?? said()}>
                <Line />
            </Show>
        ),
        host,
    );
}
