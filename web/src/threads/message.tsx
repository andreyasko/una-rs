/**
 * One message, as its channel lists it and as a thread shows it
 * (docs/web-member-threads.md, "A message"): who and when, what it says and
 * shows, and the bar every item has (social/actions.tsx) with Reply, which
 * leads to the message's own replies, however deep it is.
 *
 * - Edit puts the text in the editor in its place. An edit names the revision
 *   it was made from; when someone else was first the row shows what they
 *   wrote and the editor keeps the viewer's words and says so.
 * - A deleted message keeps its place while there are replies under it.
 *
 * The only markup taken from the API is `body_html`, which una-rs sanitized
 * when it was saved.
 */
import { createSignal, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Problem, type Me } from '../app/api';
import { failed, pressed } from '../app/chunks';
import { t } from '../app/i18n';
import { problemText } from '../app/problems';
import { hold } from '../app/realtime';
import { profileHref } from '../blocks/parts';
import { Editor, type EditorHandle } from '../compose/editor';
import { Icon } from '../frame/icon';
import { Face, Links, MediaList, When } from '../member/parts';
import { ItemBar } from '../social/actions';
import * as api from './api';
import type { Message, Said } from './model';
import type { Threads } from './store';

const viewer = pressed(() => import('../member/viewer'));

export type MessageProps = {
    m: Message;
    me: Me;
    threads: Threads;
    /** Where its replies are; null for the head of the thread that is open. */
    href: string | null;
    /** Whether the thread open beside it is its own. */
    open?: boolean;
};

export function MessageRow(props: MessageProps): JSX.Element {
    // On show, the change stream says when it is another (store.ts). A row is one message's own.
    onCleanup(hold({ type: 'thread_message', id: props.m.id, version: props.m.version }));
    return (
        <article class="tmsg" data-ui="thread-message" data-id={props.m.id} data-open={props.open ? '' : undefined} aria-labelledby={`by-${props.m.id}`}>
            <Show when={props.m.message} fallback={<Place {...props} />}>
                {(said) => <Words {...props} said={said()} />}
            </Show>
        </article>
    );
}

/** What is left of a deleted message: where it was, for the replies under it. */
function Place(props: MessageProps): JSX.Element {
    return (
        <div class="tmsg-main">
            <p id={`by-${props.m.id}`} class="muted" data-ui="message-deleted">
                {t('web.threads.deleted')}
            </p>
            <Show when={props.href}>{(href) => <ReplyLink replies={props.m.replies} href={href()} open={props.open} />}</Show>
        </div>
    );
}

function Words(props: MessageProps & { said: Said }): JSX.Element {
    const [editing, setEditing] = createSignal(false);
    const [viewing, setViewing] = createSignal<number | null>(null);
    let row: HTMLDivElement | undefined;
    const author = () => props.said.author;
    const closeEdit = () => {
        setEditing(false);
        queueMicrotask(() => row?.querySelector<HTMLElement>('[data-ui="menu-trigger"]')?.focus());
    };
    return (
        <>
            <Face p={author()} />
            <div class="tmsg-main" ref={(el: HTMLDivElement) => (row = el)}>
                <p class="tmsg-by">
                    <Show when={author()} fallback={<span id={`by-${props.m.id}`}>{t('web.item.anonymous')}</span>}>
                        {(p) => (
                            <a id={`by-${props.m.id}`} class="author" href={profileHref(p())}>
                                {p().display_name}
                            </a>
                        )}
                    </Show>
                    <span class="meta">
                        <When at={props.m.created_at} href={props.href} />
                    </span>
                    <Show when={props.said.edited_at}>
                        <span class="meta" data-ui="message-edited">
                            {t('web.thread.edited')}
                        </span>
                    </Show>
                    <Show when={props.said.moderation === 'pending'}>
                        <span class="chip" data-ui="message-pending">
                            {t('web.threads.pending')}
                        </span>
                    </Show>
                </p>
                <Show
                    when={!editing()}
                    fallback={
                        <EditBox
                            html={props.said.body_html}
                            save={async (html) => {
                                await props.threads.edit(props.m, html);
                                closeEdit();
                            }}
                            cancel={closeEdit}
                        />
                    }
                >
                    <Show when={props.said.body_html}>
                        <div class="tmsg-body body prose" data-ui="message-body" innerHTML={props.said.body_html} />
                    </Show>
                </Show>
                <MediaList media={props.said.media} alt="" open={(i) => void viewer.get().then(() => setViewing(i), failed)} />
                <Links links={props.said.links} />
                <Show when={props.said.viewer} fallback={<Show when={props.href}>{(href) => <ReplyLink replies={props.m.replies} href={href()} open={props.open} />}</Show>}>
                    {(may) => (
                        <ItemBar
                            id={props.m.id}
                            what="message"
                            viewer={may()}
                            stats={{ reactions: props.said.reactions }}
                            own={!!author() && author()?.id === props.me.active_profile_id}
                            onEdit={() => setEditing(true)}
                            remove={() => api.remove(props.m.id)}
                            onRemoved={() => props.threads.removed(props.m.id)}
                        >
                            <Show when={props.href}>{(href) => <ReplyLink replies={props.m.replies} href={href()} open={props.open} />}</Show>
                        </ItemBar>
                    )}
                </Show>
                <Show when={viewer.mod()}>
                    {(mod) => (
                        <Show when={viewing() !== null}>
                            {(() => {
                                const View = mod().Viewer;
                                return <View media={props.said.media.filter((x) => x.kind === 'image')} start={viewing() ?? 0} alt="" onClose={() => setViewing(null)} />;
                            })()}
                        </Show>
                    )}
                </Show>
            </div>
        </>
    );
}

/** To the message's replies: how many there are, or that there may be one. */
function ReplyLink(props: { replies: number; href: string; open?: boolean }): JSX.Element {
    return (
        <a class="button bordered pill mini" data-ui="message-replies" href={props.href} aria-current={props.open ? 'true' : undefined}>
            <Icon name={props.replies > 0 ? 'message-circle' : 'message-circle-reply'} />
            {props.replies > 0 ? t('web.threads.replies', { count: props.replies }) : t('web.thread.reply')}
        </a>
    );
}

function EditBox(props: { html: string; save: (html: string) => Promise<void>; cancel: () => void }): JSX.Element {
    let editor: EditorHandle | undefined;
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    // What it said when the edit began: another's edit meanwhile changes the row, not the words being written.
    const initial = props.html;
    const words = () => {
        const e = error();
        if (!e) return '';
        return e instanceof Problem && e.code === 'revision_conflict' ? t('web.threads.edit_conflict') : problemText(e);
    };
    const save = async () => {
        if (busy() || !editor) return;
        setBusy(true);
        setError(null);
        try {
            await props.save(editor.value());
        } catch (e) {
            setError(e);
        } finally {
            setBusy(false);
        }
    };
    return (
        <form
            class="tmsg-edit"
            data-ui="message-edit"
            onSubmit={(e) => {
                e.preventDefault();
                void save();
            }}
        >
            <Editor
                label={t('web.threads.edit_label')}
                initial={initial}
                compact
                handle={(h) => {
                    editor = h;
                    queueMicrotask(h.focus);
                }}
                onInput={() => setError(null)}
                onSubmit={() => void save()}
                onKey={(e) => {
                    if (e.key !== 'Escape') return false;
                    e.preventDefault();
                    e.stopPropagation();
                    props.cancel();
                    return true;
                }}
            />
            <Show when={words()}>
                <p class="form-error" role="alert" data-ui="message-edit-error">
                    {words()}
                </p>
            </Show>
            <div class="actions">
                <button type="button" class="button small" onClick={() => props.cancel()}>
                    {t('web.cancel')}
                </button>
                <button type="submit" class="button small primary" data-ui="message-edit-save" aria-disabled={busy() ? 'true' : undefined}>
                    {t('web.save')}
                </button>
            </div>
        </form>
    );
}
