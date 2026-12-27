/**
 * The composer for a short post (`POST /feed-posts`), and the same editor
 * for changing one's text (`PATCH /feed-posts/{id}`, which takes the text
 * alone). It is the form itself, open: the line it opens from is the page's
 * `timeline.post` block (member/seams.tsx, `PostBlock`), drawn with the
 * member's page, which asks for this chunk only on intent
 * (docs/web-member.md, "What the page draws first").
 *
 * - **Who posts**: the profile the session acts as, named at the top.
 * - **Who sees it** starts as the acting profile's default for new posts
 *   (`GET /me/content-defaults`, set on Settings > Privacy) outside a group,
 *   unless a draft kept another.
 * - **Whether it shows** is the API's word: the block is on the page only
 *   where the viewer may post (`GET /feeds/composer`), and
 *   `GET /forms/timeline.post` says which audiences a post may have; it
 *   shows at once, and goes only if that answer says it isn't `allowed`.
 * - **Attachments** go up as they are picked (compose/upload.ts), each with
 *   its progress, a way to take it off and, when it failed, to try again;
 *   the post waits for them.
 * - **Something longer**: More to create lists the site's add menu
 *   (`Navigation.add`) but this box's Update, each kind's form opened in the
 *   same group (`?context_id=`) when the box is a group's; the draft stays.
 * - **A poll** and **a link's preview** (`POST /link-previews`, for the first
 *   address in the text; taken off, it is hidden on the post too).
 * - **The draft** is kept in this browser as it is written, per profile
 *   (compose/draft.ts), and removed when the post is sent or discarded.
 * - **Refusals** show at their fields in the catalog's words: the text's at
 *   the editor, an upload's at its row, the poll's at the poll, the
 *   audience's at the audience; anything else above the buttons.
 * - A post una-rs holds for review says so (`moderation: pending`, where the
 *   answer carries it).
 *
 * The write carries an Idempotency-Key (app/send.ts), so a post whose answer
 * was lost is not posted twice.
 */
import { createSignal, createUniqueId, flush, For, Show, onCleanup, untrack } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { get, type Schemas } from '../app/api';
import { has, t } from '../app/i18n';
import { notify } from '../app/notify';
import * as outbox from '../app/outbox';
import { needsNetwork } from '../app/online';
import { queue, send, type First } from '../app/send';
import { activeProfile, can, me } from '../app/session';
import { swap, tag } from '../app/transition';
import { Avatar } from '../frame/frame';
import { Icon } from '../frame/icon';
import { hrefOf, labelOf, usable } from '../frame/links';
import { navigation } from '../app/navigation';
import * as api from '../social/api';
import { tell } from '../social/bus';
import { fieldWords, refusalWords } from '../social/words';
import { Beam } from '../ui/beam';
import { ChoiceSelect } from '../ui/form-controls';
import type { MenuEntry } from '../ui/menu';
import { OnIntent } from '../frame/intent';
import { draftKey, forgetDrafts, readDraft, writeDraft, type DraftPoll } from './draft';
import { Editor, type EditorHandle } from './editor';
import { otherKinds } from './kinds';
import { audienceIn, audiencesAt, type Place } from '../forms/model';
import { firstUrl, plain } from './rich';
import { upload, type Media, type Upload } from './upload';
import '../social/social.css';

type Form = Schemas['Form'];
type Activity = Schemas['Activity'];

/** The most uploads a post takes (una-rs's `MAX_MEDIA`); more is refused at `media_ids`. */
const MAX_MEDIA = 10;
/** The audiences a post may have where it goes: in a group, those the group keeps (forms/model.ts). */
const audiencesOf = (form: Form, place: Place): string[] => {
    const defs = (form.schema as { $defs?: { Audience?: { enum?: string[] } } }).$defs;
    return audiencesAt(defs?.Audience?.enum ?? ['public'], place);
};

type Attachment = { key: number; file: File; preview: string | null; progress: number; media: Media | null; error: unknown; task: Upload | null };

let made = 0;

/** Lucide's `plus`, drawn here rather than in the navigation's icons (icons.gen.ts), which every first view loads. */
const Plus = (): JSX.Element => (
    <svg class="icon" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
        <path d="M5 12h14M12 5v14" />
    </svg>
);


export function Composer(props: {
    /** A group to post into. */
    contextId?: string | null;
    /** That group is a public one, whose posts may be for everyone. */
    openGroup?: boolean;
    /** Change this post's text instead of writing a new one. */
    edit?: { item: string; html: string };
    /** Posted (the server's activity), or kept in the outbox to post later (null). */
    onDone?: (activity: Activity | null) => void;
    onCancel?: () => void;
}): JSX.Element {
    // Per profile: switching the profile a session acts as makes another composer, with that profile's draft.
    return (
        <Show when={me() && activeProfile()?.id} keyed>
            {(profile) => <Writing {...props} account={me()!.account.id} profile={profile} />}
        </Show>
    );
}

function Writing(props: Parameters<typeof Composer>[0] & { account: string; profile: string }): JSX.Element {
    const editing = props.edit;
    const others = (): MenuEntry[] =>
        otherKinds(
            (navigation()?.add?.items ?? []).filter(usable).flatMap((link) => {
                const href = hrefOf(link);
                return href ? [{ href, label: labelOf(link), icon: link.icon }] : [];
            }),
            props.contextId ?? null,
        ).map((k) => ({ kind: 'link', href: k.href, label: k.label, icon: () => <Icon name={k.icon ?? undefined} /> }));
    const key = draftKey(props.account, props.profile, props.contextId ? `new-${props.contextId}` : 'new');
    // Another account's drafts have no business in this browser once this one is signed in.
    forgetDrafts(props.account);
    const kept = editing ? null : readDraft(key);

    const [form, setForm] = createSignal<Form | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [error, setError] = createSignal<unknown>(null);
    const [attachments, setAttachments] = createSignal<Attachment[]>([]);
    const place = (): Place => (!props.contextId ? 'none' : props.openGroup ? 'public' : 'members');
    /** Who sees a post nobody chose an audience for: in a group, whom the group shows it. */
    const usual = (at = place()) => (at === 'none' ? 'public' : audienceIn(at));
    const [audience, setAudience] = createSignal(kept?.audience ?? untrack(usual));
    const [roles, setRoles] = createSignal<string[]>(kept?.roles ?? []);
    const [roleChoices, setRoleChoices] = createSignal<Schemas['AudienceRole'][]>([]);
    const [poll, setPoll] = createSignal<DraftPoll | null>(kept?.poll ?? null);
    const [preview, setPreview] = createSignal<api.LinkPreview | null>(null);
    const [restored, setRestored] = createSignal(!!kept);
    const [waitingUploads, setWaitingUploads] = createSignal(false);
    const uid = createUniqueId();
    let editor: EditorHandle | undefined;
    let root: HTMLElement | undefined;
    let picker: HTMLInputElement | undefined;
    let gone = false;
    let saveTimer: ReturnType<typeof setTimeout> | undefined;
    let previewTimer: ReturnType<typeof setTimeout> | undefined;
    let previewed: string | null = null;
    const dismissed = new Set<string>();

    onCleanup(() => {
        gone = true;
        clearTimeout(saveTimer);
        clearTimeout(previewTimer);
        for (const a of attachments()) {
            a.task?.abort();
            if (a.preview) URL.revokeObjectURL(a.preview);
        }
    });

    // Outside a group a new post starts from the acting profile's default audience, unless a draft or the person
    // chose one before it came.
    let chosen = !!kept?.audience;
    if (!editing && !props.contextId && !chosen) {
        void get<Schemas['ContentDefaults']>('/me/content-defaults').then(
            (d) => {
                if (gone || chosen) return;
                const f = form();
                if (!f || audiencesOf(f, 'none').includes(d.audience)) setAudience(d.audience);
            },
            () => {},
        );
    }
    if (!editing) {
        void get<Form>('/forms/timeline.post?notice=false').then(
            (f) => {
                if (gone) return;
                setForm(f);
                if (!audiencesOf(f, place()).includes(audience())) setAudience(usual());
            },
            () => {},
        );
    }
    const allowed = () => !!editing || form()?.allowed !== false;
    const audiences = () => (form() ? audiencesOf(form()!, place()) : [usual()]);
    const audienceName = (a: string) => (has(`form.audience.${a}`) ? t(`form.audience.${a}`) : a);
    const loadRoles = () => {
        if (roleChoices().length) return;
        void get<Schemas['AudienceRole'][]>('/content/audience-roles').then((r) => gone || setRoleChoices(r), () => {});
    };
    if (audience() === 'selected') loadRoles();

    // ---------- The draft ----------
    const save = () => {
        // Whatever was refused has been changed since.
        if (error()) setError(null);
        if (editing) return;
        clearTimeout(saveTimer);
        saveTimer = setTimeout(() => {
            if (!gone && editor) writeDraft(key, { html: editor.value(), audience: audience(), roles: roles(), poll: poll() });
        }, 400);
    };

    // ---------- The link's preview ----------
    const look = () => {
        clearTimeout(previewTimer);
        previewTimer = setTimeout(() => {
            if (gone || !editor || editing) return;
            const url = firstUrl(plain(editor.value()));
            if (url === previewed) return;
            previewed = url;
            setPreview(null);
            if (!url || dismissed.has(url)) return;
            // No preview is no problem: a page that gave nothing, a rate limit.
            send<api.LinkPreview>('POST', '/link-previews', { url }).then(
                (p) => !gone && previewed === url && p.state === 'ready' && setPreview(p),
                () => {},
            );
        }, 700);
    };

    const input = () => {
        setRestored(false);
        save();
        look();
    };

    // ---------- Attachments ----------
    const patch = (key: number, change: Partial<Attachment>) => setAttachments((list) => list.map((a) => (a.key === key ? { ...a, ...change } : a)));
    const start = (a: Attachment) => {
        const task = upload(a.file, (fraction) => gone || patch(a.key, { progress: fraction }));
        patch(a.key, { task, error: null, progress: 0 });
        task.done.then(
            (media) => gone || patch(a.key, { media, task: null, progress: 1 }),
            (e: unknown) => gone || patch(a.key, { error: e, task: null }),
        );
    };
    const attach = (files: File[]) => {
        const room = MAX_MEDIA - attachments().length;
        if (files.length > room) notify({ title: t('web.compose.attach.limit', { count: MAX_MEDIA }), kind: 'error' });
        for (const file of files.slice(0, Math.max(0, room))) {
            const a: Attachment = { key: ++made, file, preview: file.type.startsWith('image/') ? URL.createObjectURL(file) : null, progress: 0, media: null, error: null, task: null };
            setAttachments((list) => [...list, a]);
            start(a);
        }
    };
    const detach = (a: Attachment) => {
        a.task?.abort();
        if (a.preview) URL.revokeObjectURL(a.preview);
        // An upload nothing is attached to: deleted now, or by una-rs after the site's time limit.
        if (a.media) void send('DELETE', `/media/${encodeURIComponent(a.media.id)}`).catch(() => {});
        setAttachments((list) => list.filter((x) => x.key !== a.key));
        queueMicrotask(() => root?.querySelector<HTMLElement>('[data-ui="compose-attach"]')?.focus());
    };
    const uploading = () => attachments().some((a) => a.task);
    const failedUploads = () => attachments().some((a) => a.error);

    // ---------- The poll ----------
    const setOption = (i: number, value: string) => setPoll((p) => (p ? { ...p, options: p.options.map((o, at) => (at === i ? value : o)) } : p));
    const togglePoll = () => {
        // Read before it is set: a signal set here reads as it was until the page has been brought up to date.
        const adding = !poll();
        setPoll(adding ? { question: '', options: ['', ''], hidden_results: false } : null);
        save();
        if (!adding) return;
        // Drawn now, then focused: a frame later the writer may already be typing in another field.
        flush();
        root?.querySelector<HTMLElement>('[data-ui="poll-question"]')?.focus();
    };

    // ---------- Sending ----------
    const reset = () => {
        for (const a of attachments()) if (a.preview) URL.revokeObjectURL(a.preview);
        setAttachments([]);
        setPoll(null);
        setPreview(null);
        setError(null);
        setRestored(false);
        previewed = null;
        dismissed.clear();
        clearTimeout(saveTimer);
        writeDraft(key, null);
        editor?.set('');
    };
    const submit = async () => {
        if (busy() || !editor) return;
        if (uploading()) {
            setWaitingUploads(true);
            return;
        }
        setWaitingUploads(false);
        if (failedUploads()) {
            // An upload that failed is tried again or taken off first: the post would go without it.
            root?.querySelector<HTMLElement>('[data-ui="file-retry"]')?.focus();
            return;
        }
        const body_html = editor.value();
        setBusy(true);
        setError(null);
        try {
            let activity: Activity;
            if (editing) activity = await api.editFeedPost(editing.item, body_html);
            else {
                const p = poll();
                // Through the outbox (docs/web-offline.md, "The outbox"): sent at once online, as before; offline, or
                // with no answer, kept and drawn at the top of the home until it is.
                const q = await queue<Activity>(
                    'POST',
                    '/feed-posts',
                    {
                        body_html,
                        media_ids: attachments().flatMap((a) => (a.media ? [a.media.id] : [])),
                        audience: audience(),
                        ...(audience() === 'selected' ? { selected_roles: roles() } : {}),
                        ...(props.contextId ? { context_id: props.contextId } : {}),
                        ...(p ? { poll: { question: p.question.trim(), options: p.options.map((o) => o.trim()).filter(Boolean), hidden_results: p.hidden_results } } : {}),
                    },
                    { meta: { author: who() ?? null, text: plain(body_html) } },
                );
                outbox.holdOwn(q.key, true);
                let first: First<Activity>;
                try {
                    first = await q.first;
                } catch (e) {
                    // Refused at once: back in the composer with why, as before, and nowhere else.
                    outbox.holdOwn(q.key, false);
                    outbox.dismiss(q.key);
                    throw e;
                }
                if ('queued' in first) {
                    notify({ title: t('web.outbox.post_queued') });
                    // Kept: the composer empties, and the post comes in at the top of the home softly, as a new one does.
                    void swap(
                        () => {
                            reset();
                            outbox.holdOwn(q.key, false);
                            props.onDone?.(null);
                        },
                        'same',
                        { new: () => tag(document.querySelector(`main [data-ui="feed-pending"][data-key="${CSS.escape(q.key)}"]`), 'row') },
                        'list',
                    );
                    return;
                }
                activity = first.sent;
                // Its card comes in by the composer's own word below, then the outbox lets it go.
                queueMicrotask(() => outbox.holdOwn(q.key, false));
                // A preview taken off while writing stays off the post.
                for (const link of activity.object.links) {
                    if (dismissed.has(link.url)) void send('DELETE', `/content/${encodeURIComponent(activity.object.id)}/links/${encodeURIComponent(link.id)}`).catch(() => {});
                }
                if (dismissed.size) activity = { ...activity, object: { ...activity.object, links: activity.object.links.filter((l) => !dismissed.has(l.url)) } };
            }
            const held = (activity.object as { moderation?: string }).moderation === 'pending';
            notify({ title: held ? t('web.compose.held') : editing ? t('web.saved') : t('web.compose.posted'), kind: held ? 'info' : 'success' });
            const posted = activity;
            const done = () => {
                if (!editing) {
                    reset();
                    tell({ type: 'posted', activity: posted });
                } else tell({ type: 'changed', activity: posted });
                props.onDone?.(posted);
            };
            // A new post comes into its feed softly, the rest of the page as it is (docs/web-transitions.md, "Lists").
            if (editing) done();
            else void swap(done, 'same', { new: () => tag(document.querySelector(`main :is([data-ui="feed-card"], [data-ui="feed-row"])[data-id="${CSS.escape(posted.id)}"]`), 'row') }, 'list');
        } catch (e) {
            setError(e);
            // Focus goes to the first field una-rs refused, so its words are read; drawn now, so it is there to focus when the words show.
            flush();
            root?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
        } finally {
            setBusy(false);
        }
    };
    const cancel = () => {
        if (!editing) reset();
        props.onCancel?.();
    };

    const bodyError = () => fieldWords(error(), 'body_html');
    const mediaError = () => fieldWords(error(), 'media_ids');
    const pollQuestionError = () => fieldWords(error(), 'poll.question');
    const pollOptionsError = () => fieldWords(error(), 'poll.options') ?? (pollQuestionError() ? null : fieldWords(error(), 'poll'));
    const audienceError = () => fieldWords(error(), 'audience', 'selected_profiles', 'selected_roles', 'context_id');
    // Getters, so a refusal coming or going changes the select's attributes without making it again.
    const audienceAria = {
        get 'aria-invalid'() {
            return audienceError() ? 'true' : undefined;
        },
        get 'aria-describedby'() {
            return audienceError() ? `${uid}-audience-error` : undefined;
        },
    };
    const otherError = () => (error() ? refusalWords(error(), 'body_html', 'media_ids', 'poll', 'audience', 'selected_profiles', 'selected_roles', 'context_id') : '');
    const who = () => activeProfile();

    return (
        <Show when={allowed()}>
            <section class={editing ? 'composer editing ui-beam-host' : 'composer block ui-beam-host'} data-ui="composer" aria-label={editing ? t('web.compose.edit') : t('web.compose.title')} ref={(el: HTMLElement) => (root = el)}>
                <form
                    class="composer-form"
                    data-ui="compose-form"
                    aria-busy={busy() ? 'true' : undefined}
                    onSubmit={(e) => {
                        e.preventDefault();
                        void submit();
                    }}
                >
                    <Show when={!editing}>
                        <p class="composer-who" data-ui="compose-who">
                            <Avatar name={who()?.display_name ?? ''} src={who()?.avatar} />
                            <span>{t('web.compose.as', { name: who()?.display_name ?? '' })}</span>
                        </p>
                    </Show>
                    <Show when={restored()}>
                        <p class="muted small" role="status" data-ui="compose-restored">
                            {t('web.compose.restored')}
                        </p>
                    </Show>
                    <Editor
                        label={editing ? t('web.compose.edit') : t('web.compose.text')}
                        placeholder={t('web.compose.prompt')}
                        initial={editing ? editing.html : (kept?.html ?? '')}
                        invalid={!!bodyError()}
                        describedBy={bodyError() ? `${uid}-body-error` : undefined}
                        handle={(h) => {
                            editor = h;
                            queueMicrotask(() => h.focus());
                        }}
                        onInput={input}
                        onFiles={editing || !can('media.upload') ? undefined : attach}
                        onSubmit={() => void submit()}
                    />
                    <Show when={bodyError()}>
                        {(words) => (
                            <span class="field-error" id={`${uid}-body-error`} role="alert" data-ui="field-error" data-field="body_html">
                                {words()}
                            </span>
                        )}
                    </Show>

                    <Show when={attachments().length}>
                        <ul class="composer-files" data-ui="compose-files" aria-label={t('web.compose.attachments')}>
                            <For each={attachments()} keyed={(a) => a.key}>
                                {(a) => (
                                    <li data-ui="compose-file" data-state={a().error ? 'failed' : a().media ? 'ready' : 'uploading'}>
                                        <Show when={a().preview} fallback={<span class="composer-file-kind" aria-hidden="true" />}>
                                            <img src={a().preview ?? ''} alt="" width="48" height="48" />
                                        </Show>
                                        <span class="composer-file-name">
                                            <span class="composer-file-title">{a().file.name}</span>
                                            <Show when={a().task}>
                                                <progress max="100" value={Math.round(a().progress * 100)} aria-label={t('web.compose.uploading', { name: a().file.name })} />
                                            </Show>
                                            <Show when={a().error}>
                                                <span class="field-error" role="alert" data-ui="file-error">
                                                    {refusalWords(a().error)}
                                                </span>
                                            </Show>
                                        </span>
                                        <Show when={a().error}>
                                            <button type="button" class="button small" data-ui="file-retry" onClick={() => start(a())}>
                                                {t('web.retry')}
                                            </button>
                                        </Show>
                                        <button type="button" class="button ghost icon small" data-ui="file-remove" aria-label={t('web.compose.remove', { name: a().file.name })} onClick={() => detach(a())}>
                                            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                                <path d="M18 6 6 18M6 6l12 12" />
                                            </svg>
                                        </button>
                                    </li>
                                )}
                            </For>
                        </ul>
                    </Show>
                    <Show when={mediaError()}>
                        {(words) => (
                            <span class="field-error" role="alert" data-ui="field-error" data-field="media_ids">
                                {words()}
                            </span>
                        )}
                    </Show>

                    <Show when={poll()}>
                        {(p) => (
                            <fieldset class="composer-poll" data-ui="compose-poll">
                                <legend class="ui-label">{t('web.compose.poll')}</legend>
                                <label class="visually-hidden" for={`${uid}-question`}>
                                    {t('web.compose.poll.question')}
                                </label>
                                <input
                                    id={`${uid}-question`}
                                    class="ui-input"
                                    data-ui="poll-question"
                                    maxlength="300"
                                    placeholder={t('web.compose.poll.question')}
                                    value={p().question}
                                    aria-invalid={pollQuestionError() ? 'true' : undefined}
                                    aria-describedby={pollQuestionError() ? `${uid}-question-error` : undefined}
                                    onInput={(e) => {
                                        setPoll({ ...p(), question: e.currentTarget.value });
                                        save();
                                    }}
                                />
                                <Show when={pollQuestionError()}>
                                    {(words) => (
                                        <span class="field-error" id={`${uid}-question-error`} role="alert" data-ui="field-error" data-field="poll.question">
                                            {words()}
                                        </span>
                                    )}
                                </Show>
                                <For each={p().options.map((_, i) => i)}>
                                    {(i) => (
                                        <div class="ui-row">
                                            <input
                                                class="ui-input"
                                                data-ui="poll-option"
                                                maxlength="200"
                                                aria-label={t('web.compose.poll.option', { number: i + 1 })}
                                                placeholder={t('web.compose.poll.option', { number: i + 1 })}
                                                value={p().options[i] ?? ''}
                                                aria-invalid={pollOptionsError() && i === 0 ? 'true' : undefined}
                                                aria-describedby={pollOptionsError() ? `${uid}-options-error` : undefined}
                                                onInput={(e) => {
                                                    setOption(i, e.currentTarget.value);
                                                    save();
                                                }}
                                            />
                                            <Show when={p().options.length > 2}>
                                                <button
                                                    type="button"
                                                    class="button ghost icon small"
                                                    aria-label={t('web.compose.poll.remove_option', { number: i + 1 })}
                                                    onClick={() => {
                                                        setPoll({ ...p(), options: p().options.filter((_, at) => at !== i) });
                                                        save();
                                                    }}
                                                >
                                                    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                                        <path d="M18 6 6 18M6 6l12 12" />
                                                    </svg>
                                                </button>
                                            </Show>
                                        </div>
                                    )}
                                </For>
                                <Show when={pollOptionsError()}>
                                    {(words) => (
                                        <span class="field-error" id={`${uid}-options-error`} role="alert" data-ui="field-error" data-field="poll.options">
                                            {words()}
                                        </span>
                                    )}
                                </Show>
                                <div class="actions start">
                                    <Show when={p().options.length < 10}>
                                        <button type="button" class="button small" data-ui="poll-add" onClick={() => setPoll({ ...p(), options: [...p().options, ''] })}>
                                            {t('web.compose.poll.add_option')}
                                        </button>
                                    </Show>
                                    <label class="composer-check">
                                        <input
                                            type="checkbox"
                                            checked={p().hidden_results}
                                            onChange={(e) => {
                                                setPoll({ ...p(), hidden_results: e.currentTarget.checked });
                                                save();
                                            }}
                                        />
                                        <span>{t('web.compose.poll.hidden')}</span>
                                    </label>
                                </div>
                            </fieldset>
                        )}
                    </Show>

                    <Show when={preview()}>
                        {(p) => (
                            <div class="composer-preview" data-ui="compose-preview">
                                {/* The picture is una-rs's own copy, by its path on this origin; any other address isn't shown. */}
                                <Show when={p().image?.path.startsWith('/api/') ? p().image : null}>{(image) => <img src={image().path} alt="" width="64" height="64" loading="lazy" />}</Show>
                                <span class="composer-file-name">
                                    <span class="composer-file-title">{p().title || p().host}</span>
                                    <small class="muted">{p().host}</small>
                                </span>
                                <button
                                    type="button"
                                    class="button ghost icon small"
                                    data-ui="preview-remove"
                                    aria-label={t('web.compose.preview.remove')}
                                    onClick={() => {
                                        dismissed.add(p().url);
                                        setPreview(null);
                                        editor?.focus();
                                    }}
                                >
                                    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                                        <path d="M18 6 6 18M6 6l12 12" />
                                    </svg>
                                </button>
                            </div>
                        )}
                    </Show>

                    <Show when={audience() === 'selected' && !editing}>
                        <fieldset class="composer-roles" data-ui="compose-roles">
                            <legend class="ui-label">{t('web.compose.roles')}</legend>
                            <For each={roleChoices()}>
                                {(role) => (
                                    <label class="composer-check">
                                        <input
                                            type="checkbox"
                                            checked={roles().includes(role.key)}
                                            onChange={(e) => {
                                                setRoles(e.currentTarget.checked ? [...roles(), role.key] : roles().filter((r) => r !== role.key));
                                                save();
                                            }}
                                        />
                                        <span>{role.title}</span>
                                    </label>
                                )}
                            </For>
                        </fieldset>
                    </Show>
                    <Show when={audienceError()}>
                        {(words) => (
                            <span class="field-error" id={`${uid}-audience-error`} role="alert" data-ui="field-error" data-field="audience">
                                {words()}
                            </span>
                        )}
                    </Show>
                    <Show when={waitingUploads() && uploading()}>
                        <p class="muted small" role="status" data-ui="compose-waiting">
                            {t('web.compose.wait_uploads')}
                        </p>
                    </Show>
                    <Show when={otherError()}>
                        {(words) => (
                            <p class="form-error" role="alert" data-ui="compose-error">
                                {words()}
                            </p>
                        )}
                    </Show>

                    <div class="composer-foot">
                        <Show when={!editing}>
                            <input
                                ref={(el: HTMLInputElement) => (picker = el)}
                                type="file"
                                multiple
                                hidden
                                data-ui="compose-file-input"
                                onChange={(e) => {
                                    attach(Array.from(e.currentTarget.files ?? []));
                                    e.currentTarget.value = '';
                                }}
                            />
                            <Show when={can('media.upload')}>
                                <button type="button" class="button small" data-ui="compose-attach" aria-disabled={attachments().length >= MAX_MEDIA || needsNetwork() ? 'true' : undefined} title={needsNetwork()} onClick={() => attachments().length < MAX_MEDIA && !needsNetwork() && picker?.click()}>
                                    {t('web.compose.attach')}
                                </button>
                            </Show>
                            <button type="button" class="button small" data-ui="compose-poll-toggle" aria-pressed={poll() ? 'true' : 'false'} onClick={togglePoll}>
                                {t('web.compose.poll')}
                            </button>
                            <Show when={others().length}>
                                <OnIntent
                                    load={() => import('../ui/menu')}
                                    arrows
                                    button={(on) => (
                                        <button type="button" class="button small icon" aria-label={t('web.compose.other')} aria-haspopup="menu" aria-expanded="false" data-ui="compose-other" {...on}>
                                            <Plus />
                                        </button>
                                    )}
                                >
                                    {(m, focus) => (
                                        <m.Menu
                                            trigger={<Plus />}
                                            label={t('web.compose.other')}
                                            triggerClass="button small icon"
                                            popupClass="ui-menu-create"
                                            native={false}
                                            entries={others()}
                                            openOnMount={focus}
                                            pendingLabel={t('web.pending')}
                                            align="start"
                                        />
                                    )}
                                </OnIntent>
                            </Show>
                            <div class="composer-audience" data-ui="compose-audience">
                                <label class="visually-hidden" for={`${uid}-audience`}>
                                    {t('form.audience')}
                                </label>
                                <ChoiceSelect
                                    id={`${uid}-audience`}
                                    size="small"
                                    required
                                    choices={audiences().map((a) => ({ value: a, label: audienceName(a) }))}
                                    value={audience()}
                                    onChange={(a) => {
                                        if (!a || a === audience()) return;
                                        chosen = true;
                                        setAudience(a);
                                        if (a === 'selected') loadRoles();
                                        save();
                                    }}
                                    aria={audienceAria}
                                />
                            </div>
                        </Show>
                        <span class="grow" />
                        <button type="button" class="button small" data-ui="compose-cancel" onClick={cancel}>
                            {editing ? t('web.cancel') : t('web.compose.discard')}
                        </button>
                        <button type="submit" class="button small primary" data-ui="compose-submit" aria-disabled={busy() || failedUploads() ? 'true' : undefined}>
                            {editing ? t('web.save') : t('web.compose.post')}
                        </button>
                    </div>
                </form>
                {/* Posting waits for the uploads: the composer shows it's at work until they're in (ui/beam.tsx). */}
                <Beam active={waitingUploads() && uploading()} />
            </section>
        </Show>
    );
}
