/** What a viewer can do on una-rs items: react, save, repost, comment, follow, join, subscribe. */
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Input, InputMulti, NeoButton, NeoButtonLink, NeoButtonRef } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { useCurrentUser } from 'app/context/user';
import { Icon } from 'app/ui/atoms/icon';
import { getPath, rs, type Schema } from 'app/lib/una-rs/client';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import { useObjectState } from 'app/lib/object-state';
import { BAR_HEIGHT, BAR_ITEM_WIDTH, BAR_PADDING, ReactionBar, ReactionPopover, type ReactionItem } from 'app/ui/molecules/objects/reactions';
import { patchCached, refreshLists, staleCached, textToHtml, withReaction } from 'app/lib/una-rs/actions';
import { discard, send as sendWrite, settled, useWaiting } from 'app/lib/una-rs/pending';
import { refreshMyGroups } from 'app/lib/una-rs/my-groups';
import { RsLinks } from './attachments';
import { MediaTiles, usePickAndUpload } from './media';
import { RsStats } from './common';

type ItemViewer = Schema<'ItemViewer'>;

/**
 * Local state that starts over when its source changes (a refetch brought
 * new data), reset while rendering rather than from an effect.
 */
function useSynced<T>(source: T): [T, (value: T) => void] {
    const key = JSON.stringify(source);
    const [state, setState] = useState({ key, value: source });
    if (state.key !== key) setState({ key, value: source });
    const value = state.key === key ? state.value : source;
    return [value, (next: T) => setState({ key, value: next })];
}

/** Emoji of the reaction kinds una-rs offers by default; a site's own kinds show their label. */
const REACTION_EMOJI: Record<string, string> = {
    like: '👍',
    love: '❤️',
    laugh: '😂',
    wow: '😮',
    sad: '😢',
    angry: '😠',
};

/** The site's reaction kinds (`/reactions`), the default first. */
function useReactionKinds(): string[] {
    const { data } = useQuery({
        queryKey: ['una-rs', 'reaction-kinds'],
        queryFn: ({ signal }) => getPath<string[]>('/api/v1/reactions', signal),
        staleTime: 30 * 60_000,
    });
    return Array.isArray(data) && data.length ? data : ['like'];
}

/**
 * React, with the count. A tap gives the site's default reaction or takes
 * back the viewer's; hover (web) or a long press opens the others. Every
 * copy of the item on screen shares the result, and it rolls back when
 * una-rs refuses.
 */
export function ReactButton({ id, viewer, count }: { id: string; viewer: ItemViewer; count?: number }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const messages = useCatalog();
    const kinds = useReactionKinds();
    const [state, setState] = useObjectState(`una-rs-reaction-${id}`, { reaction: viewer.reaction ?? null, count: count ?? 0 }, (p) => p);
    const title = (kind: string) => messages[`reaction.${kind}`] ?? t(kind.charAt(0).toUpperCase() + kind.slice(1));
    const react = async (kind: string | null) => {
        const before = state;
        const delta = (kind ? 1 : 0) - (before.reaction ? 1 : 0);
        setState({ reaction: kind, count: Math.max(0, before.count + delta) });
        patchCached(qc, id, (item) => withReaction(item, kind));
        // Offline, it waits on the device and goes out when the connection is back.
        const result = await settled(
            sendWrite({
                method: kind ? 'PUT' : 'DELETE',
                path: `/api/v1/content/${id}/reaction`,
                body: kind ? { kind } : undefined,
                slot: 'reaction:' + id,
                kind: 'reaction',
            }),
        );
        if (result.status !== 'refused') return;
        setState((now: typeof before) => (now.reaction === kind ? before : now));
        patchCached(qc, id, (item) => withReaction(item, before.reaction));
        staleCached(qc, id);
    };
    const mine = state.reaction;
    const emoji = mine ? REACTION_EMOJI[mine] : undefined;
    const button = (
        <NeoButtonRef
            style="borderless"
            controlSize="small"
            expoUI={false}
            disabled={!viewer.can_react}
            selected={!!mine}
            image={
                emoji ? (
                    <Text className="text-base leading-none">{emoji}</Text>
                ) : (
                    <Icon icon="ThumbsUp" size={16} fill={mine ? 'currentColor' : 'none'} className={mine ? 'text-accent-foreground' : 'text-muted-foreground'} />
                )
            }
            label={count !== undefined && state.count > 0 ? String(state.count) : undefined}
            accessibilityLabel={mine ? `${title(mine)}, ${t('Remove reaction')}` : t('React')}
            sound={{ cue: 'toggle', group: 'reactions' }}
        />
    );
    const items: ReactionItem[] = kinds.map((kind) => ({ name: kind, title: title(kind), emoji: REACTION_EMOJI[kind] ?? '' }));
    return (
        <ReactionPopover
            trigger={button}
            onPress={() => void react(mine ? null : kinds[0]!)}
            disabled={!viewer.can_react}
            panelWidth={items.length * BAR_ITEM_WIDTH + BAR_PADDING}
            panelHeight={BAR_HEIGHT}
        >
            <ReactionBar
                items={items}
                getIcon={(kind) => REACTION_EMOJI[kind] ?? 'SmilePlus'}
                mine={mine ? [mine] : []}
                atLimit={false}
                onSelect={(kind) => void react(kind === mine ? null : kind)}
            />
        </ReactionPopover>
    );
}

export function FavoriteButton({ id, viewer }: { id: string; viewer: ItemViewer }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const [saved, setSaved] = useObjectState(`una-rs-favorite-${id}`, viewer.favorited, (p) => !!p);
    const toggle = async () => {
        const next = !saved;
        setSaved(next);
        const mark = (favorited: boolean) =>
            patchCached(qc, id, (item) => ({ ...item, viewer: item.viewer && { ...item.viewer, favorited } }));
        mark(next);
        const result = await settled(
            sendWrite({ method: next ? 'PUT' : 'DELETE', path: `/api/v1/content/${id}/favorite`, slot: 'favorite:' + id, kind: 'favorite' }),
        );
        if (result.status !== 'refused') return;
        setSaved(!next);
        mark(!next);
        staleCached(qc, id);
    };
    return (
        <NeoButton
            style="borderless"
            controlSize="small"
            selected={saved}
            image={<Icon icon="Bookmark" size={16} fill={saved ? 'currentColor' : 'none'} className={saved ? 'text-accent-foreground' : 'text-muted-foreground'} />}
            accessibilityLabel={saved ? t('Remove from saved') : t('Save')}
            sound={{ cue: 'toggle', group: 'reactions' }}
            onPress={() => void toggle()}
        />
    );
}

/** Reposts a feed item; una-rs has no undo, so a repost stays. */
export function RepostButton({ activity }: { activity: Schema<'Activity'> }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const [state, setState] = useSynced({ reposted: !!activity.viewer?.reposted, count: activity.object.stats.reposts });
    if (!activity.viewer?.can_repost) return null;
    const repost = async () => {
        const before = state;
        setState({ reposted: true, count: state.count + 1 });
        patchCached(qc, activity.id, (a) => ({ ...a, viewer: a.viewer && { ...a.viewer, reposted: true } }));
        const result = await settled(
            sendWrite({ method: 'POST', path: `/api/v1/activities/${activity.id}/repost`, slot: 'repost:' + activity.id, kind: 'repost' }),
        );
        if (result.status === 'refused') {
            setState(before);
            patchCached(qc, activity.id, (a) => ({ ...a, viewer: a.viewer && { ...a.viewer, reposted: false } }));
            staleCached(qc, activity.id);
            return;
        }
        void refreshLists(qc, (e) => e.includes('/timeline') || e.includes('/feeds/home'));
    };
    return (
        <NeoButton
            style="borderless"
            controlSize="small"
            disabled={state.reposted}
            selected={state.reposted}
            image={<Icon icon="Repeat2" size={16} className={state.reposted ? 'text-green-600' : 'text-muted-foreground'} />}
            label={state.count > 0 ? String(state.count) : undefined}
            accessibilityLabel={state.reposted ? t('Reposted') : t('Repost')}
            onPress={() => void repost()}
        />
    );
}

/** The comment count, leading to the item where people comment. */
export function CommentsLink({ href, count }: { href: string; count: number }) {
    const { t } = useTranslation();
    return (
        <NeoButtonLink
            href={href}
            style="borderless"
            controlSize="small"
            image={<Icon icon="MessageCircle" size={16} className="text-muted-foreground" />}
            label={count > 0 ? String(count) : undefined}
            accessibilityLabel={t('Comments')}
        />
    );
}

/**
 * The action row of an item: react, comments, repost (feed items) and save.
 * Guests see the counts.
 */
/** A link to an item's edit page, for viewers who may edit it. */
export function EditLink({ href }: { href: string }) {
    const { t } = useTranslation();
    return (
        <NeoButtonLink
            href={href}
            style="borderless"
            controlSize="small"
            image={<Icon icon="Pencil" size={16} className="text-muted-foreground" />}
            accessibilityLabel={t('Edit')}
        />
    );
}

export function ItemActions({ id, viewer, stats, href, edit, activity }: {
    id: string;
    viewer: ItemViewer | null | undefined;
    stats: { reactions: number; comments: number; reposts?: number };
    href?: string;
    /** The item's edit page, shown when the viewer may edit it. */
    edit?: string;
    activity?: Schema<'Activity'>;
}) {
    if (!viewer) return <RsStats reactions={stats.reactions} comments={stats.comments} reposts={stats.reposts} />;
    return (
        <Row className="items-center gap-1 -ml-2">
            <ReactButton id={id} viewer={viewer} count={stats.reactions} />
            {href ? (
                <CommentsLink href={href} count={stats.comments} />
            ) : (
                stats.comments > 0 && <RsStats comments={stats.comments} />
            )}
            {activity && <RepostButton activity={activity} />}
            <View className="flex-1" />
            {edit && viewer.can_edit && <EditLink href={edit} />}
            <FavoriteButton id={id} viewer={viewer} />
        </Row>
    );
}

/** A text box and a send button; sends `body` and clears on success. */
function Composer({ placeholder, submitLabel, onSend, autoFocus, minLines = 1 }: {
    placeholder: string;
    submitLabel: string;
    onSend: (text: string) => Promise<string | null>;
    autoFocus?: boolean;
    minLines?: number;
}) {
    const [text, setText] = useState('');
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const send = async () => {
        if (!text.trim() || busy) return;
        setBusy(true);
        setError(null);
        const failure = await onSend(text);
        setBusy(false);
        if (failure) setError(failure);
        else setText('');
    };
    return (
        <View className="gap-2">
            <InputMulti
                value={text}
                onChangeText={setText}
                placeholder={placeholder}
                autoFocus={autoFocus}
                accessibilityLabel={placeholder}
                style={{ minHeight: 22 * minLines + 18 }}
            />
            <Row className="items-center justify-end gap-3">
                {!!error && <Text role="alert" className="flex-1 text-sm text-destructive-text">{error}</Text>}
                <NeoButton style="borderedProminent" controlSize="small" label={submitLabel} loading={busy} disabled={!text.trim()} onPress={() => void send()} />
            </Row>
        </View>
    );
}

/** Why a change was refused, in a sentence; codes come from una-rs. */
export function useRefusal() {
    const { t } = useTranslation();
    return (error: unknown) => {
        const code = (error as { code?: string } | undefined)?.code;
        if (code === 'comments_closed') return t('Comments are closed.');
        if (code === 'rate_limited' || code === 'quota_exceeded') return t('Too many at once. Try again in a minute.');
        if (code === 'permission_denied') return t("You can't do that here.");
        if (code === 'invalid_input') return t('Check what you wrote and try again.');
        return t("That didn't go through. Try again.");
    };
}

/**
 * Posts or comments made while una-rs couldn't be reached, under the box
 * they were written in: waiting, sending, or why una-rs refused them.
 */
export function WaitingWrites({ kind, target }: { kind: string; target: string }) {
    const { t } = useTranslation();
    const refusal = useRefusal();
    const waiting = useWaiting().filter((w) => w.kind === kind && w.target === target);
    if (!waiting.length) return null;
    return (
        <View className="gap-2" role="status">
            {waiting.map((w) => (
                <Row key={w.key} className="items-center gap-2 rounded-xl bg-bubble px-3 py-2">
                    <Icon icon={w.refused ? 'CircleAlert' : 'Clock'} size={14} className={w.refused ? 'text-destructive-text' : 'text-muted-foreground'} />
                    <View className="flex-1 gap-0.5">
                        {!!w.label && <Text numberOfLines={2} className="text-sm text-foreground">{w.label}</Text>}
                        <Text className={w.refused ? 'text-xs text-destructive-text' : 'text-xs text-muted-foreground'}>
                            {w.refused ? refusal(w.refused) : w.sending ? t('Sending…') : t('Waiting for a connection. It will be sent when you are back online.')}
                        </Text>
                    </View>
                    {!w.sending && (
                        <NeoButton
                            style="borderless"
                            controlSize="mini"
                            image={<Icon icon="X" size={14} />}
                            accessibilityLabel={w.refused ? t('Dismiss') : t('Discard')}
                            onPress={() => discard(w.key)}
                        />
                    )}
                </Row>
            ))}
        </View>
    );
}

/** Writes a comment on an item, or a reply to a comment. */
export function CommentComposer({ targetId, parentId, onPosted, autoFocus }: {
    targetId: string;
    parentId?: string;
    onPosted: (comment: Schema<'Comment'>) => void;
    autoFocus?: boolean;
}) {
    const { t } = useTranslation();
    const refusal = useRefusal();
    return (
        <View className="gap-2">
            <Composer
                placeholder={parentId ? t('Write a reply') : t('Write a comment')}
            submitLabel={parentId ? t('Reply') : t('Comment')}
            autoFocus={autoFocus}
            onSend={async (body) => {
                const sent = await sendWrite<Schema<'Comment'>>({
                    method: 'POST',
                    path: `/api/v1/content/${targetId}/comments`,
                    body: { body: body.trim(), parent_id: parentId ?? null },
                    kind: 'comment',
                    label: body.trim(),
                    target: parentId ?? targetId,
                });
                if (sent.status === 'refused') return refusal(sent.error);
                if (sent.status === 'sent') onPosted(sent.data);
                // Offline: it waits under the box and shows in the thread once sent.
                else if (sent.status === 'queued') void sent.settled.then((r) => {
                    if (r.status === 'sent') onPosted(r.data);
                });
                return null;
            }}
        />
        <WaitingWrites kind="comment" target={parentId ?? targetId} />
        </View>
    );
}

/** Posts to the viewer's own timeline; feeds that show it refresh. */
/** The feed's post box; with `contextId`, it posts into that group. */
export function FeedComposer({ contextId }: { contextId?: string } = {}) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const refusal = useRefusal();
    const [text, setText] = useState('');
    const [poll, setPoll] = useState<PollDraft | null>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [dismissed, setDismissed] = useState<string[]>([]);
    const [media, setMedia] = useState<string[]>([]);
    const picks = usePickAndUpload(true, 'image,video');
    const preview = useLinkPreview(text, dismissed);
    const options = poll?.options.map((o) => o.trim()).filter(Boolean) ?? [];
    const ready = !picks.busy && (poll ? !!poll.question.trim() && options.length >= 2 : !!text.trim() || media.length > 0);

    const send = async () => {
        if (!ready || busy) return;
        setBusy(true);
        setError(null);
        const closed = dismissed;
        const sent = await sendWrite<Schema<'Activity'>>({
            method: 'POST',
            path: '/api/v1/feed-posts',
            body: {
                body_html: text.trim() ? textToHtml(text) : '',
                ...(contextId ? { context_id: contextId } : {}),
                ...(media.length ? { media_ids: media } : {}),
                ...(poll ? { poll: { question: poll.question.trim(), options, hidden_results: poll.hidden } } : {}),
            },
            kind: 'post',
            label: poll?.question.trim() || text.trim(),
            target: contextId ?? 'feed',
        });
        if (sent.status === 'refused') {
            setBusy(false);
            setError(refusal(sent.error));
            return;
        }
        // A preview the author closed stays off the post.
        const posted = async (activity: Schema<'Activity'> | undefined) => {
            const item = activity?.object;
            if (!item) return;
            await Promise.all(
                item.links
                    .filter((l) => closed.includes(l.url))
                    .map((l) => rs().DELETE('/api/v1/content/{id}/links/{link_id}', { params: { path: { id: item.id, link_id: l.id } } })),
            );
            await refreshLists(qc, (e) => e.includes('/feeds/') || e.includes('/timeline'));
        };
        if (sent.status === 'sent') await posted(sent.data);
        // Offline: it waits under the box and goes out when the connection is back.
        else if (sent.status === 'queued') void sent.settled.then((r) => {
            if (r.status === 'sent') void posted(r.data);
        });
        setBusy(false);
        setText('');
        setPoll(null);
        setDismissed([]);
        setMedia([]);
    };

    return (
        <View className="gap-2 rounded-2xl bg-card p-3 shadow-card-outline dark:shadow-card-outline-deep">
            <InputMulti
                value={text}
                onChangeText={setText}
                placeholder={poll ? t('Say something about your poll (optional)') : t("What's on your mind?")}
                accessibilityLabel={t("What's on your mind?")}
                style={{ minHeight: 22 * 2 + 18 }}
            />
            {preview && (
                <View>
                    <RsLinks links={[preview]} />
                    <View className="absolute right-2 top-2">
                        <NeoButton
                            style="glass"
                            controlSize="mini"
                            borderShape="circle"
                            image={<Icon icon="X" size={14} />}
                            accessibilityLabel={t('Remove preview')}
                            onPress={() => setDismissed([...dismissed, preview.url])}
                        />
                    </View>
                </View>
            )}
            <MediaTiles ids={media} picks={picks} onRemove={(id) => setMedia(media.filter((m) => m !== id))} />
            <WaitingWrites kind="post" target={contextId ?? 'feed'} />
            {poll && <PollDraftEditor value={poll} onChange={setPoll} />}
            <Row className="items-center justify-end gap-3">
                {!!(error || picks.error) && <Text role="alert" className="flex-1 text-sm text-destructive-text">{error || picks.error}</Text>}
                <NeoButton
                    style="borderless"
                    controlSize="small"
                    image={<Icon icon="ImagePlus" size={16} />}
                    label={t('Photo or video')}
                    loading={picks.busy}
                    disabled={picks.busy}
                    onPress={() => void picks.pick((stored) => setMedia((prev) => [...prev, ...stored.map((m) => m.id)]))}
                />
                {!poll && (
                    <NeoButton
                        style="borderless"
                        controlSize="small"
                        image={<Icon icon="ChartBar" size={16} />}
                        label={t('Poll')}
                        onPress={() => setPoll({ question: '', options: ['', ''], hidden: false })}
                    />
                )}
                <NeoButton style="borderedProminent" controlSize="small" label={t('Post')} loading={busy} disabled={!ready} onPress={() => void send()} />
            </Row>
        </View>
    );
}

type PollDraft = { question: string; options: string[]; hidden: boolean };

/** A poll being written in the feed composer: a question and 2 to 10 answers. */
function PollDraftEditor({ value, onChange }: { value: PollDraft; onChange: (poll: PollDraft | null) => void }) {
    const { t } = useTranslation();
    const setOption = (i: number, title: string) => onChange({ ...value, options: value.options.map((o, j) => (j === i ? title : o)) });
    return (
        <View className="gap-2 rounded-xl bg-muted/50 p-3">
            <Row className="items-center justify-between">
                <Text className="text-sm font-semibold text-card-foreground">{t('Poll')}</Text>
                <NeoButton style="borderless" controlSize="small" role="destructive" label={t('Remove poll')} onPress={() => onChange(null)} />
            </Row>
            <Input value={value.question} onChangeText={(question: string) => onChange({ ...value, question })} placeholder={t('Question')} accessibilityLabel={t('Question')} maxLength={300} />
            {value.options.map((option, i) => (
                <Row key={i} className="items-center gap-2">
                    <View className="flex-1">
                        <Input
                            value={option}
                            onChangeText={(title: string) => setOption(i, title)}
                            placeholder={t('Answer {{n}}', { n: i + 1 })}
                            accessibilityLabel={t('Answer {{n}}', { n: i + 1 })}
                            maxLength={200}
                        />
                    </View>
                    {value.options.length > 2 && (
                        <NeoButton
                            style="borderless"
                            controlSize="small"
                            image="X"
                            accessibilityLabel={t('Remove answer')}
                            onPress={() => onChange({ ...value, options: value.options.filter((_, j) => j !== i) })}
                        />
                    )}
                </Row>
            ))}
            <Row className="items-center justify-between">
                {value.options.length < 10 ? (
                    <NeoButton style="borderless" controlSize="small" image="Plus" label={t('Add answer')} onPress={() => onChange({ ...value, options: [...value.options, ''] })} />
                ) : (
                    <View />
                )}
                <NeoButton
                    style={value.hidden ? 'bordered' : 'borderless'}
                    controlSize="small"
                    image={value.hidden ? 'EyeOff' : 'Eye'}
                    label={value.hidden ? t('Results after voting') : t('Results for everyone')}
                    onPress={() => onChange({ ...value, hidden: !value.hidden })}
                />
            </Row>
        </View>
    );
}

/** The first web address in `text`, without punctuation after it. */
function firstUrl(text: string): string | null {
    const match = /https?:\/\/[^\s<>"']+/i.exec(text);
    return match ? match[0].replace(/[.,;:!?)\]]+$/, '') : null;
}

/**
 * A preview of the first link in a draft, fetched once typing pauses; none
 * for links the author closed or pages that gave nothing to show.
 */
function useLinkPreview(text: string, dismissed: string[]): Schema<'LinkPreview'> | null {
    const [url, setUrl] = useState<string | null>(null);
    const found = firstUrl(text);
    useEffect(() => {
        const timer = setTimeout(() => setUrl(found), 700);
        return () => clearTimeout(timer);
    }, [found]);
    const { data } = useQuery({
        queryKey: ['una-rs', 'link-preview', url],
        queryFn: async () => (await rs().POST('/api/v1/link-previews', { body: { url: url! } })).data ?? null,
        enabled: !!url,
        staleTime: 10 * 60_000,
        retry: false,
    });
    if (!found || !data || data.state !== 'ready') return null;
    // The server's form of the address: compare both.
    if (dismissed.includes(data.url) || dismissed.includes(found)) return null;
    return data;
}

/** Follow and unfollow, with follower counts. Hidden on your own profile and for guests. */
export function FollowBar({ profileId }: { profileId: string }) {
    const { t } = useTranslation();
    const count = (n: number, one: string, many: string) => t(n === 1 ? one : many, { count: n });
    const query = useQuery({
        queryKey: ['una-rs', 'connections', profileId],
        queryFn: async () => (await rs().GET('/api/v1/profiles/{id}/connections', { params: { path: { id: profileId } } })).data ?? null,
    });
    const [following, setFollowing] = useSynced(!!query.data?.viewer?.following);
    const [followers, setFollowers] = useSynced(query.data?.followers ?? 0);
    const data = query.data;
    if (!data) return null;
    const toggle = async () => {
        const next = !following;
        setFollowing(next);
        setFollowers(followers + (next ? 1 : -1));
        // Offline, it waits on the device and goes out when the connection is back.
        const result = await settled(
            sendWrite({ method: next ? 'POST' : 'DELETE', path: `/api/v1/profiles/${profileId}/follow`, slot: 'follow:' + profileId, kind: 'follow' }),
        );
        if (result.status === 'refused') {
            setFollowing(!next);
            setFollowers(followers);
        }
    };
    return (
        <Row className="items-center gap-4 flex-wrap">
            <Text className="text-sm text-muted-foreground">{count(followers, '{{count}} follower', '{{count}} followers')}</Text>
            <Text className="text-sm text-muted-foreground">{t('{{count}} following', { count: data.following })}</Text>
            {data.viewer && (
                <NeoButton
                    style={following ? 'bordered' : 'borderedProminent'}
                    controlSize="small"
                    label={following ? t('Following') : t('Follow')}
                    accessibilityLabel={following ? t('Unfollow') : t('Follow')}
                    sound={{ cue: 'toggle', group: 'reactions' }}
                    onPress={() => void toggle()}
                />
            )}
        </Row>
    );
}

/** Join, ask to join, cancel or leave a group, by its join policy and the viewer's membership. */
/** Join or leave a group; `onChange` hears the membership status before and after. */
export function JoinButton({ group, onChange }: { group: Schema<'Group'>; onChange?: (before: string | null, after: string | null) => void }) {
    const { t } = useTranslation();
    const { currentUser } = useCurrentUser();
    const qc = useQueryClient();
    const [status, setStatus] = useSynced<string | null>(group.viewer?.status ?? null);
    const [error, setError] = useState(false);
    if (!currentUser) return null;
    // Where the viewer may post, and the member counts on group cards.
    const changed = () => Promise.all([refreshMyGroups(qc), refreshLists(qc, (e) => e.includes('/groups'))]);
    if (status === 'banned' || status === 'invited' || group.viewer?.role === 'owner') return null;
    if (!status && group.join_policy === 'invite') return null;
    const slot = 'membership:' + group.id;
    // Offline, joining and leaving wait on the device: the button shows what
    // will happen, and una-rs's answer replaces it once sent.
    const join = async () => {
        setError(false);
        const before = status;
        const guess = group.join_policy === 'approval' ? 'pending' : 'active';
        setStatus(guess);
        const result = await settled(
            sendWrite<Schema<'JoinResult'>>({ method: 'POST', path: `/api/v1/groups/${group.id}/membership`, body: {}, slot, kind: 'membership' }),
        );
        if (result.status === 'refused') {
            setStatus(before);
            return setError(true);
        }
        const after = result.status === 'sent' && result.data ? result.data.status : guess;
        onChange?.(before, after);
        setStatus(after);
        await changed();
    };
    const leave = async () => {
        setError(false);
        const before = status;
        setStatus(null);
        const result = await settled(sendWrite({ method: 'DELETE', path: `/api/v1/groups/${group.id}/membership`, slot, kind: 'membership' }));
        if (result.status === 'refused') {
            setStatus(before);
            return setError(true);
        }
        onChange?.(before, null);
        await changed();
    };
    const label = status === 'active' ? t('Leave') : status === 'pending' ? t('Cancel request') : group.join_policy === 'approval' ? t('Ask to join') : t('Join');
    return (
        <Row className="items-center gap-2">
            <NeoButton style={status ? 'bordered' : 'borderedProminent'} controlSize="small" label={label} onPress={() => void (status ? leave() : join())} />
            {status === 'pending' && <Text className="text-xs text-muted-foreground">{t('Waiting for approval')}</Text>}
            {error && <Text role="alert" className="text-xs text-destructive-text">{t("That didn't go through. Try again.")}</Text>}
        </Row>
    );
}

/** Hear about new replies to a discussion. */
export function SubscribeButton({ id, subscribed }: { id: string; subscribed: boolean }) {
    const { t } = useTranslation();
    const [on, setOn] = useSynced(subscribed);
    const toggle = async () => {
        const next = !on;
        setOn(next);
        const result = await settled(
            sendWrite({ method: next ? 'PUT' : 'DELETE', path: `/api/v1/discussions/${id}/subscription`, slot: 'subscription:' + id, kind: 'subscription' }),
        );
        if (result.status === 'refused') setOn(!next);
    };
    return (
        <NeoButton
            style="bordered"
            controlSize="small"
            image={<Icon icon={on ? 'BellRing' : 'Bell'} size={16} className="text-muted-foreground" />}
            label={on ? t('Subscribed') : t('Subscribe')}
            selected={on}
            onPress={() => void toggle()}
        />
    );
}

/**
 * Going and Maybe on an event, and taking the answer back, as UNA's event
 * join button. Offline, the answer waits on the device; una-rs's reply (or
 * a refusal: the event is full or over) replaces the guess.
 */
export function RsvpButtons({ event, onChange }: { event: Schema<'Event'>; onChange?: (event: Schema<'Event'>) => void }) {
    const { t } = useTranslation();
    const { currentUser } = useCurrentUser();
    const qc = useQueryClient();
    const [rsvp, setRsvp] = useSynced<string | null>(event.viewer?.rsvp ?? null);
    const [problem, setProblem] = useState<string | null>(null);
    if (!currentUser || !event.viewer) return null;
    const over = new Date(event.ends_at ?? event.starts_at).getTime() < Date.now();
    if (over && !rsvp) return null;
    const answer = async (status: 'going' | 'maybe' | null) => {
        setProblem(null);
        const before = rsvp;
        setRsvp(status);
        const write = status
            ? sendWrite({ method: 'PUT', path: `/api/v1/events/${event.id}/rsvp`, body: { status }, slot: 'rsvp:' + event.id, kind: 'rsvp' })
            : sendWrite({ method: 'DELETE', path: `/api/v1/events/${event.id}/rsvp`, slot: 'rsvp:' + event.id, kind: 'rsvp' });
        const result = await settled(write);
        if (result.status === 'refused') {
            setRsvp(before);
            return setProblem(result.error?.code ?? 'failed');
        }
        // The event as it is now: answering changes who's going.
        if (result.status === 'sent') {
            const fresh = (result.data as Schema<'Event'> | undefined)?.id
                ? (result.data as Schema<'Event'>)
                : await getPath<Schema<'Event'>>(`/api/v1/events/${event.id}`).catch(() => null);
            if (fresh) onChange?.(fresh);
        }
        await refreshLists(qc, (endpoint) => endpoint.includes('/events'));
    };
    const choice = (status: 'going' | 'maybe', label: string) => (
        <NeoButton
            style={rsvp === status ? 'borderedProminent' : 'bordered'}
            controlSize="small"
            label={label}
            disabled={over}
            accessibilityState={{ selected: rsvp === status }}
            onPress={() => void answer(rsvp === status ? null : status)}
        />
    );
    return (
        <View className="gap-2">
            <Row className="items-center gap-2 flex-wrap">
                {choice('going', t('Going'))}
                {choice('maybe', t('Maybe'))}
                {!!rsvp && !over && <NeoButton style="borderless" controlSize="small" label={t('Not going')} onPress={() => void answer(null)} />}
            </Row>
            {problem && (
                <Text role="alert" className="text-xs text-destructive-text">
                    {problem === 'event_full' ? t('The event is full.') : problem === 'event_ended' ? t('The event is over.') : t("That didn't go through. Try again.")}
                </Text>
            )}
        </View>
    );
}
