/**
 * The messenger (docs/web-member-messenger.md): the app's own screen at
 * every address under `/messages`, filling the main column beside the rail
 * and as tall as the window. Its own width decides the layout (a container
 * query, messages.css): from 680 px the inbox and the open conversation side
 * by side, the inbox staying as conversations change; below, one at a time,
 * the inbox a page and a conversation another, with the phone bar giving way
 * to the composer.
 *
 * On wide screens `/messages` with nothing chosen shows an empty pane: the
 * newest conversation isn't opened by itself, so opening the inbox marks
 * nothing read. A new conversation, saved messages and a conversation's
 * details are chunks of their own.
 */
import { createSignal, lazy, Loading, Match, onCleanup, onSettled, Switch } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Me } from '../app/api';
import { patient } from '../app/chunks';
import { t } from '../app/i18n';
import { useLocation } from '../app/router';
import { useTitle } from '../frame/title';
import { InboxView } from './inbox';
import { messageIn, type Screen } from './routes';
import { ThreadView } from './thread';
import { Wait } from '../ui/wait';
import '../social/social.css';
import './messages.css';

const NewConversation = lazy(patient(() => import('./new').then((m) => ({ default: m.NewConversation }))));
const Saved = lazy(patient(() => import('./saved').then((m) => ({ default: m.Saved }))));

export function Messenger(props: { screen: Screen; me: Me }): JSX.Element {
    const location = useLocation();
    const pane = () => props.screen.kind !== 'inbox';
    const open = () => (props.screen.kind === 'conversation' || props.screen.kind === 'details' ? props.screen.id : null);
    // The inbox and the empty pane name the page; a conversation names itself.
    useTitle(() => (pane() ? null : t('web.messages.title')));
    let root: HTMLDivElement | undefined;
    const [top, setTop] = createSignal(0);
    const measure = () => {
        if (root) setTop(Math.max(0, Math.round(root.getBoundingClientRect().top + scrollY)));
    };
    onSettled(measure);
    addEventListener('resize', measure);
    onCleanup(() => removeEventListener('resize', measure));
    return (
        // The messenger fills the window: no footer under it (frame/footer.tsx).
        <div class="messenger-room" data-ui="messenger-room" data-footer="off">
            <div
                class="messenger"
                data-ui="messenger"
                data-pane={pane() ? props.screen.kind : undefined}
                style={{ '--messenger-top': `${top()}px` }}
                ref={(el: HTMLDivElement) => (root = el)}
            >
                <section class="messenger-inbox" aria-labelledby="messages-heading">
                    <InboxView screen={props.screen} me={props.me} open={open()} />
                </section>
                <section class="messenger-pane" aria-label={pane() ? undefined : t('web.messages.choose')}>
                    <Switch fallback={<Empty />}>
                        {/* Keyed by the message the address names too: a reply's quote opens history at what it answers. */}
                        <Match when={open() && `${open()}#${messageIn(location.hash) ?? ''}`} keyed>
                            {(key) => <ThreadView id={key.split('#')[0]!} at={key.split('#')[1] || null} me={props.me} details={props.screen.kind === 'details' ? { tab: props.screen.tab, q: props.screen.q } : null} />}
                        </Match>
                        <Match when={props.screen.kind === 'new'}>
                            <Loading fallback={<Wait class="messenger-wait" />}>
                                <NewConversation to={props.screen.kind === 'new' ? props.screen.to : []} me={props.me} />
                            </Loading>
                        </Match>
                        <Match when={props.screen.kind === 'saved'}>
                            <Loading fallback={<Wait class="messenger-wait" />}>
                                <Saved me={props.me} />
                            </Loading>
                        </Match>
                    </Switch>
                </section>
            </div>
        </div>
    );
}


/** Wide screens with no conversation chosen. */
function Empty(): JSX.Element {
    return (
        <div class="messenger-empty" data-ui="messenger-empty">
            <p>{t('web.messages.choose')}</p>
            <a class="button" href="/messages/new" data-ui="messages-new-empty">
                {t('web.messages.new')}
            </a>
        </div>
    );
}
