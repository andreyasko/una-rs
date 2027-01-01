/**
 * `/sign-up?invite=ws_…` where the site signs people in with emailed codes:
 * an invitation to a workspace, taken without a password (docs/workspaces.md,
 * "Coming in without a password"). It says who asks, into what and as what,
 * takes the address, the code and a name (pages/email-code.tsx), and opens
 * the room the invitation is to.
 *
 * Somebody signed in joins with one press, under the name they have here. An
 * account that was there already signs in and then takes the invitation; one
 * made here took it with its sign-up. An invitation that has ended says so,
 * and lets whoever came in by it before sign in again. What one is asked
 * into stands beside the form, and above it where the page is narrow. A lazy
 * route, drawn by pages/sign-up.tsx.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Schemas } from '../app/api';
import { backToWorkspace, checkInvitation, joinWorkspace, landing, switchProfile } from '../app/auth';
import { t } from '../app/i18n';
import { useNavigate } from '../app/router';
import { activeProfile, me } from '../app/session';
import { Avatar } from '../frame/frame';
import { useTitle } from '../frame/title';
import { EmailCode } from './email-code';
import { Alert } from './sign-in-parts';

type Check = Schemas['WorkspaceInvitationCheck'];

export function Entry(props: { invite: string }): JSX.Element {
    const navigate = useNavigate();
    const [invitation, setInvitation] = createSignal<Check>();
    const [loadError, setLoadError] = createSignal<unknown>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [busy, setBusy] = createSignal(false);
    /** Signed in as somebody the invitation isn't for: another address is asked for. */
    const [other, setOther] = createSignal(false);
    const title = () => {
        const i = invitation();
        return !i ? t('page.sign_up') : i.valid ? t('web.entry.title', { workspace: i.workspace ?? '' }) : t('web.entry.ended');
    };
    useTitle(title);
    const load = () => {
        setLoadError(null);
        checkInvitation(props.invite).then(setInvitation, setLoadError);
    };
    load();

    /** The room it is to, or the workspace's home when it is to none or to several. */
    const arrive = () => {
        const rooms = invitation()?.groups ?? [];
        navigate(rooms.length === 1 ? `/groups/${rooms[0].id}/threads` : '/', { replace: true });
    };
    const join = async () => {
        try {
            await switchProfile((await joinWorkspace(props.invite, activeProfile()?.display_name ?? '')).profile_id);
        } catch (err) {
            if (!(err instanceof Problem) || err.code !== 'already_member') throw err;
            await backToWorkspace(invitation()?.workspace ?? '');
        }
        arrive();
    };
    /** The join, its problems said on this page: signing in has put the form away by now. */
    const press = async () => {
        if (busy()) return;
        setBusy(true);
        setOther(false);
        setError(null);
        try {
            await join();
        } catch (err) {
            setError(err);
            if (err instanceof Problem && err.code === 'invitation_other_address') setOther(true);
        } finally {
            setBusy(false);
        }
    };
    const room = () => invitation()?.groups.map((g) => g.name).join(', ');
    const asks = () => {
        const i = invitation()!;
        const words = { inviter: i.inviter ?? '', room: room() ?? '' };
        return t(room() ? 'web.entry.asks_room' : 'web.entry.asks', words);
    };

    const Ended = () => (
        <div class="card beside" data-ui="entry-ended">
            <header>
                <h1>{t('web.entry.ended')}</h1>
                <p class="say muted">{t('web.entry.ended.text')}</p>
            </header>
            <div class="stack">
                <EmailCode done={async () => navigate(await landing(), { replace: true })} />
            </div>
        </div>
    );
    return (
        <div class="page auth" data-ui="entry" aria-busy={invitation() || loadError() ? undefined : 'true'}>
            <Show
                when={invitation()}
                fallback={
                    <Show when={loadError()}>
                        <div class="card stack">
                            <h1>{t('page.sign_up')}</h1>
                            <Alert error={loadError()} />
                            <button type="button" class="button primary wide" onClick={load}>
                                {t('web.retry')}
                            </button>
                        </div>
                    </Show>
                }
            >
                <Show when={invitation()!.valid} fallback={<Ended />}>
                    <div class="card beside" data-ui="entry-open">
                        <header>
                            <Avatar name={invitation()!.workspace ?? ''} large />
                            <h1>{title()}</h1>
                            <p class="say" data-ui="entry-asks">
                                {asks()}
                            </p>
                            <Show when={invitation()!.role === 'guest'}>
                                <p class="say muted small" data-ui="entry-guest">
                                    {t('web.entry.guest')}
                                </p>
                            </Show>
                        </header>
                        <div class="stack">
                            <Show when={me() && !other()} fallback={<EmailCode invite={props.invite} only={invitation()!.email} done={(made) => (made ? arrive() : press())} />}>
                                <Alert error={error()} />
                                <button type="button" class="button primary wide" data-ui="entry-join" aria-disabled={busy() ? 'true' : undefined} onClick={() => void press()}>
                                    {t('web.entry.join_as', { name: activeProfile()?.display_name ?? '' })}
                                </button>
                                <p class="muted small center">
                                    <button type="button" class="button link" onClick={() => setOther(true)}>
                                        {t('web.entry.someone_else')}
                                    </button>
                                </p>
                            </Show>
                        </div>
                    </div>
                </Show>
            </Show>
        </div>
    );
}
