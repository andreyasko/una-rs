/**
 * The account's standing, said in the frame above the page while it limits what the account may do
 * (docs/web-frame.md, "Standing"): an unconfirmed email, a profile waiting for approval, a suspension. It comes from
 * `me().standing`, so a signed-in page draws it with its first paint at its final size (the shell carries `/me`), and
 * it follows the realtime socket's `me` frames: confirming the address in another tab takes it away there and here,
 * as a view transition.
 *
 * It can't be dismissed: Collapse folds it to its title for the rest of the browser's session. For `unconfirmed` it
 * names the address, sends the link again (`resendVerification`, then a minute before the next, and the server's
 * three an hour said in words when they are spent), and leads to the Email settings to change the address.
 *
 * A write refused for the standing (`email_unverified`, `profile_pending`, `account_suspended`) unfolds it and
 * moves focus to it (`reveal`), as the confirm dialog opens for `confirmation_required`.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Schemas } from '../app/api';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { me, onStandingSwap } from '../app/session';

type Standing = Schemas['AccountStanding'];
type State = NonNullable<Standing['state']>;

/** Seconds between two links the notice sends; the server takes three an hour. */
const COOLDOWN = 60;
const FOLDED = 'una.standing.folded';
const NEXT = 'una.standing.resend';

/** sessionStorage, which may be missing or throw: then nothing is kept past the page. */
function kept(key: string): string | null {
    try {
        return sessionStorage.getItem(key);
    } catch {
        return null;
    }
}
function keep(key: string, value: string | null) {
    try {
        if (value === null) sessionStorage.removeItem(key);
        else sessionStorage.setItem(key, value);
    } catch {
        // Kept for this page only.
    }
}

/** Folded for this browser's session, by the state folded: another standing comes unfolded. */
const [folded, setFolded] = createSignal(kept(FOLDED));
/** When the next link may be sent (ms since the epoch), kept across pages of the session. */
const [next, setNext] = createSignal(Number(kept(NEXT)) || 0);
const [said, setSaid] = createSignal('');

/** Unfolds the notice and moves focus to it: a write was refused for the standing it says. */
export function reveal() {
    setFolded(null);
    keep(FOLDED, null);
    queueMicrotask(() => document.querySelector<HTMLElement>('[data-ui="standing"]')?.focus());
}

// The notice leaves (or comes) as a transition when the standing changes while a page shows: the update is the
// draw, with the notice named on the side that has it. Its chunk is the router's, already here once the page is up.
onStandingSwap((update) => {
    import('../app/transition').then(
        (vt) => void vt.swap(update, 'same', { old: () => vt.tag(document.querySelector('[data-ui="standing"]'), 'standing'), new: () => vt.tag(document.querySelector('[data-ui="standing"]'), 'standing') }).catch(() => {}),
        () => update(),
    );
});

export function StandingNotice(): JSX.Element {
    const standing = () => me()?.standing ?? null;
    return (
        <Show when={standing()?.state}>
            {(state) => <Notice state={state()} standing={standing()!} />}
        </Show>
    );
}

function Notice(props: { state: State; standing: Standing }): JSX.Element {
    const isFolded = () => folded() === props.state;
    const can = (action: Schemas['StandingAction']) => props.standing.actions.includes(action);
    const [now, setNow] = createSignal(Date.now());
    const timer = setInterval(() => next() > Date.now() && setNow(Date.now()), 1000);
    onCleanup(() => clearInterval(timer));
    const wait = () => Math.max(0, Math.ceil((next() - now()) / 1000));
    const [busy, setBusy] = createSignal(false);

    const resend = async () => {
        if (busy() || wait() > 0) return;
        setBusy(true);
        try {
            const { send } = await import('../app/send');
            await send('POST', '/auth/email/resend');
            setSaid(t('web.standing.resent', { email: props.standing.email ?? '' }));
            later(COOLDOWN);
        } catch (e) {
            if (e instanceof Problem && e.code === 'rate_limited') {
                const seconds = e.retryAfter ?? 3600;
                setSaid(t('web.standing.limited', { minutes: Math.max(1, Math.ceil(seconds / 60)) }));
                later(seconds);
            } else setSaid(problemText(e));
        } finally {
            setBusy(false);
        }
    };
    const later = (seconds: number) => {
        const at = Date.now() + seconds * 1000;
        setNext(at);
        setNow(Date.now());
        keep(NEXT, String(at));
    };
    const fold = () => {
        const to = isFolded() ? null : props.state;
        setFolded(to);
        keep(FOLDED, to);
    };

    return (
        <section class="standing-notice" data-ui="standing" data-state={props.state} data-folded={isFolded() ? '' : undefined} aria-labelledby="standing-title" tabindex="-1">
            <div class="standing-words">
                <h2 class="standing-title" id="standing-title">
                    {t(`web.standing.${props.state}.title`)}
                </h2>
                <Show when={!isFolded()}>
                    <p class="standing-text" id="standing-text" data-ui="standing-text">
                        {t(`web.standing.${props.state}.text`, { email: props.standing.email ?? '' })}
                    </p>
                </Show>
            </div>
            <div class="standing-actions">
                <Show when={!isFolded() && can('resend_verification')}>
                    <button type="button" class="button small primary" data-ui="standing-resend" aria-disabled={busy() || wait() > 0 ? 'true' : undefined} onClick={() => void resend()}>
                        {wait() > 0 ? t('web.standing.wait', { seconds: wait() }) : t('web.standing.resend')}
                    </button>
                </Show>
                <Show when={!isFolded() && can('change_email')}>
                    <a class="button small" href="/settings/account#email" data-ui="standing-change">
                        {t('web.standing.change')}
                    </a>
                </Show>
                <button type="button" class="button small ghost" data-ui="standing-fold" aria-expanded={isFolded() ? 'false' : 'true'} aria-controls="standing-text" onClick={fold}>
                    {isFolded() ? t('web.standing.unfold') : t('web.standing.fold')}
                </button>
            </div>
            <Show when={!isFolded()}>
                <p class="standing-said muted small" role="status" data-ui="standing-said">
                    {said()}
                </p>
            </Show>
        </section>
    );
}

/** Why a write isn't open to the viewer now, in words for where it is (`web.standing.compose.*`), or null. */
export function limitedWords(kind: 'compose' | 'feed'): string | null {
    const state = me()?.standing?.state;
    return state ? t(`web.standing.${kind}.${state}`) : null;
}
