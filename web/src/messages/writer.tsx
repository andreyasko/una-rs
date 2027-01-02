/**
 * The composer at the foot of a conversation and of a new one
 * (docs/web-member-messenger.md, "The composer"), and of a channel and a
 * thread (docs/web-member-threads.md): compose/editor.tsx, the
 * post composer's editor, with its marks behind a button and the `@`
 * suggestions from the conversation's members.
 *
 * - Enter sends on a keyboard, Shift+Enter is a new line; on touch Enter is
 *   a new line and Send sends.
 * - Attach (and files dropped or pasted): compose/upload.ts, up to ten, each
 *   with its progress, Remove and Try again; Send waits for them.
 * - Reply shows "Replying to …" above the field; Escape takes it off.
 * - Edit (or Arrow Up in an empty field for the viewer's last message) puts
 *   the text in the field with "Editing" above it; Enter saves, Escape gives
 *   up. Attachments of a message aren't changed.
 * - The draft is kept per conversation (compose/draft.ts), removed once
 *   what it held was sent.
 * - Typing is told at most every three seconds.
 * - A refused message is given back (`restore`): its words, files and reply
 *   in the field again, to change and send.
 * - When the viewer may not write, a line says why instead.
 */
import { createSignal, createUniqueId, For, onCleanup, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Profile, Schemas } from '../app/api';
import { t } from '../app/i18n';
import { needsNetwork } from '../app/online';
import { status } from '../app/live';
import { problemText } from '../app/problems';
import { can } from '../app/session';
import { draftKey, readDraft, writeDraft } from '../compose/draft';
import { Editor, type EditorHandle } from '../compose/editor';
import { upload, type Upload } from '../compose/upload';
import { enterSends, TYPING_EVERY_MS, type Message } from './model';
import './writer.css';

type Media = Schemas['Media'];
type Attached = { key: string; file: File; progress: number; media?: Media; error?: unknown; up?: Upload };
const MAX_FILES = 10;

export type WriterHandle = {
    reply: (m: Message) => void;
    edit: (m: Message) => void;
    focus: () => void;
    /** A refused message given back: its words, files and reply in the field again, to change and send anew. */
    restore: (back: { html: string; media: Media[]; replyTo: Message | null }) => void;
};

export function Writer(props: {
    label: string;
    placeholder: string;
    /** Where the draft is kept: `message-{id}`, or `message-new`. */
    slot: string;
    me: Schemas['Me'];
    /** Why the viewer may not write; null when they may. */
    refusal: string | null;
    /** Who `@` offers. */
    people?: (q: string) => Promise<Profile[]>;
    send: (html: string, media: Media[], replyTo: Message | null) => void | Promise<boolean>;
    save?: (m: Message, html: string) => Promise<void>;
    /** The viewer's last message, for Arrow Up. */
    last?: () => Message | null;
    typing?: () => void;
    handle?: (h: WriterHandle) => void;
    /** What names the one replied to. */
    nameOf?: (m: Message) => string;
}): JSX.Element {
    const id = createUniqueId();
    const key = () => draftKey(props.me.account.id, props.me.active_profile_id ?? '', props.slot);
    let editor: EditorHandle | undefined;
    // Read back at once after a write (an upload started, then its progress): a plain copy beside the signal.
    let attached: Attached[] = [];
    const [files, setFilesSignal] = createSignal<Attached[]>(attached);
    const setFiles = (next: Attached[]) => {
        attached = next;
        setFilesSignal(next);
    };
    const [replying, setReplying] = createSignal<Message | null>(null);
    const [editing, setEditing] = createSignal<Message | null>(null);
    const [error, setError] = createSignal<unknown>(null);
    const [empty, setEmpty] = createSignal(true);
    const [busy, setBusy] = createSignal(false);
    const touch = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches;
    let told = 0;
    onCleanup(() => attached.forEach((f) => f.up?.abort()));

    const kept = readDraft(key());
    const keep = () => {
        if (editing()) return;
        writeDraft(key(), { html: editor?.value() ?? '', audience: null, roles: [], poll: null });
    };
    const changed = () => {
        setEmpty(!(editor?.value() ?? ''));
        setError(null);
        keep();
        if (props.typing && !editing() && Date.now() - told > TYPING_EVERY_MS) {
            told = Date.now();
            props.typing();
        }
    };

    // ---------- Attachments ----------
    const start = (f: Attached) => {
        const up = upload(f.file, (progress) => setFiles(attached.map((x) => (x.key === f.key ? { ...x, progress } : x))));
        setFiles(attached.map((x) => (x.key === f.key ? { ...x, up, error: undefined, progress: 0 } : x)));
        up.done.then(
            (media) => setFiles(attached.map((x) => (x.key === f.key ? { ...x, media, up: undefined, progress: 1 } : x))),
            (e: unknown) => setFiles(attached.map((x) => (x.key === f.key ? { ...x, error: e, up: undefined } : x))),
        );
    };
    const attach = (list: File[]) => {
        const room = MAX_FILES - attached.length;
        if (room <= 0) {
            setError(t('web.messages.attach.limit', { count: MAX_FILES }));
            return;
        }
        const added = list.slice(0, room).map((file) => ({ key: createUniqueId(), file, progress: 0 }));
        setFiles([...attached, ...added]);
        added.forEach(start);
    };
    const remove = (f: Attached) => {
        f.up?.abort();
        setFiles(attached.filter((x) => x.key !== f.key));
    };
    const uploading = () => attached.some((f) => !f.media && !f.error);

    // ---------- Sending ----------
    const clear = () => {
        editor?.set('');
        setEmpty(true);
        setFiles([]);
        setReplying(null);
        setEditing(null);
    };
    const submit = async () => {
        if (busy() || props.refusal) return;
        const html = editor?.value() ?? '';
        const e = editing();
        if (e && props.save) {
            if (!html) return;
            setBusy(true);
            try {
                await props.save(e, html);
                clear();
                const draft = readDraft(key());
                if (draft) editor?.set(draft.html);
                setEmpty(!(editor?.value() ?? ''));
            } catch (x) {
                setError(problemText(x));
            } finally {
                setBusy(false);
            }
            return;
        }
        if (uploading()) {
            setError(t('web.messages.wait_uploads'));
            return;
        }
        const media = attached.flatMap((f) => (f.media ? [f.media] : []));
        if (!html && !media.length) return;
        const replyTo = replying();
        setBusy(true);
        try {
            const done = await props.send(html, media, replyTo);
            if (done === false) return;
            clear();
            // The message is on its way with its own copy: the draft is gone once it was handed over.
            writeDraft(key(), null);
        } catch (x) {
            // Not taken: the words stay in the field, to change or send again.
            setError(x);
            return;
        } finally {
            setBusy(false);
        }
        editor?.focus();
    };
    const onKey = (e: KeyboardEvent): boolean => {
        if (enterSends(e, touch)) {
            e.preventDefault();
            void submit();
            return true;
        }
        if (e.key === 'Escape' && (replying() || editing())) {
            e.preventDefault();
            e.stopPropagation();
            if (editing()) {
                clear();
                const draft = readDraft(key());
                if (draft) editor?.set(draft.html);
                setEmpty(!(editor?.value() ?? ''));
            } else setReplying(null);
            return true;
        }
        if (e.key === 'ArrowUp' && !(editor?.value() ?? '') && props.last) {
            const mine = props.last();
            if (mine) {
                e.preventDefault();
                beginEdit(mine);
                return true;
            }
        }
        return false;
    };
    const beginEdit = (m: Message) => {
        keep();
        setReplying(null);
        setEditing(m);
        editor?.set(m.body_html);
        setEmpty(false);
        editor?.focus();
    };
    props.handle?.({
        reply: (m) => {
            setEditing(null);
            setReplying(m);
            editor?.focus();
        },
        edit: beginEdit,
        focus: () => editor?.focus(),
        restore: (back) => {
            setEditing(null);
            setReplying(back.replyTo);
            editor?.set(back.html);
            setEmpty(!back.html);
            setError(null);
            // Uploaded already: each is attached as done, its file only a name.
            setFiles(back.media.slice(0, MAX_FILES).map((media) => ({ key: createUniqueId(), file: new File([], media.original_name), progress: 1, media })));
            keep();
            editor?.focus();
        },
    });
    const offline = () => status() === 'waiting';

    return (
        <Show
            when={!props.refusal}
            fallback={
                <p class="writer-refused" data-ui="writer-refused" role="note">
                    {props.refusal}
                </p>
            }
        >
            <form
                class="writer"
                data-ui="writer"
                onSubmit={(e) => {
                    e.preventDefault();
                    void submit();
                }}
            >
                <Show when={replying()}>
                    {(r) => (
                        <div class="writer-context" data-ui="writer-replying">
                            <span>
                                {t('web.messages.replying', { name: props.nameOf?.(r()) ?? '' })} <span class="muted">{r().text.slice(0, 80)}</span>
                            </span>
                            <button type="button" class="button ghost icon small" aria-label={t('web.messages.reply_cancel')} onClick={() => setReplying(null)}>
                                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                    <path d="M18 6 6 18M6 6l12 12" />
                                </svg>
                            </button>
                        </div>
                    )}
                </Show>
                <Show when={editing()}>
                    <div class="writer-context" data-ui="writer-editing">
                        <span>{t('web.messages.editing')}</span>
                        <button
                            type="button"
                            class="button ghost icon small"
                            aria-label={t('web.messages.edit_cancel')}
                            onClick={() => {
                                clear();
                                const draft = readDraft(key());
                                if (draft) editor?.set(draft.html);
                            }}
                        >
                            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                <path d="M18 6 6 18M6 6l12 12" />
                            </svg>
                        </button>
                    </div>
                </Show>
                <Show when={files().length}>
                    <ul class="writer-files" aria-label={t('web.compose.attachments')}>
                        <For each={files()}>
                            {(f) => (
                                <li class="writer-file" data-ui="writer-file" data-state={f.media ? 'done' : f.error ? 'failed' : 'uploading'}>
                                    <span class="writer-file-name">{f.file.name}</span>
                                    <Show when={!f.media && !f.error}>
                                        <progress max="1" value={f.progress} aria-label={t('web.compose.uploading', { name: f.file.name })} />
                                    </Show>
                                    <Show when={f.error}>
                                        <span class="field-error">{problemText(f.error)}</span>
                                        <button type="button" class="button small" onClick={() => start(f)}>
                                            {t('web.retry')}
                                        </button>
                                    </Show>
                                    <button type="button" class="button ghost icon small" aria-label={t('web.compose.remove', { name: f.file.name })} onClick={() => remove(f)}>
                                        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                                            <path d="M18 6 6 18M6 6l12 12" />
                                        </svg>
                                    </button>
                                </li>
                            )}
                        </For>
                    </ul>
                </Show>
                <div class="writer-row">
                    {/* A file goes up as it is picked, which needs the network: a message's text can wait in the outbox, an upload can't. */}
                    <Show when={can('media.upload')}>
                        <label class="button ghost icon writer-attach" title={needsNetwork() ?? t('web.compose.attach')} aria-disabled={needsNetwork() ? 'true' : undefined}>
                            <span class="visually-hidden">{t('web.compose.attach')}</span>
                            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                <path d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551" />
                            </svg>
                            <input
                                type="file"
                                multiple
                                class="visually-hidden"
                                data-ui="writer-attach"
                                disabled={!!needsNetwork()}
                                onChange={(e) => {
                                    const input = e.currentTarget;
                                    attach(Array.from(input.files ?? []));
                                    input.value = '';
                                }}
                            />
                        </label>
                    </Show>
                    <div class="writer-field">
                        <Editor
                            label={props.label}
                            placeholder={props.placeholder}
                            initial={kept?.html ?? ''}
                            compact
                            describedBy={error() ? `${id}-error` : offline() ? `${id}-offline` : undefined}
                            handle={(h) => {
                                editor = h;
                                setEmpty(!h.value());
                            }}
                            onInput={changed}
                            onFiles={can('media.upload') ? attach : undefined}
                            onKey={onKey}
                            people={props.people}
                        />
                    </div>
                    <button type="submit" class="button primary writer-send" data-ui="writer-send" aria-disabled={busy() || offline() || (empty() && !files().length) ? 'true' : undefined} disabled={offline()}>
                        {editing() ? t('web.messages.save_edit') : t('web.messages.send')}
                    </button>
                </div>
                <Show when={error()}>
                    {(words) => (
                        <p class="field-error" id={`${id}-error`} role="alert" data-ui="writer-error">
                            {typeof words() === 'string' ? (words() as string) : problemText(words())}
                        </p>
                    )}
                </Show>
                <Show when={offline()}>
                    <p class="muted writer-offline" id={`${id}-offline`} data-ui="writer-offline">
                        {t('web.messages.offline')}
                    </p>
                </Show>
            </form>
        </Show>
    );
}
