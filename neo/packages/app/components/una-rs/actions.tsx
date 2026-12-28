/** What a viewer can do on una-rs items: react, save, repost, comment, follow, join, subscribe. */
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { InputMulti, NeoButton, NeoButtonLink, NeoButtonRef } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { useCurrentUser } from 'app/context/user';
import { Icon } from 'app/ui/atoms/icon';
import { getPath, rs, type Schema } from 'app/lib/una-rs/client';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import { useObjectState } from 'app/lib/object-state';
import { BAR_HEIGHT, BAR_ITEM_WIDTH, BAR_PADDING, ReactionBar, ReactionPopover, type ReactionItem } from 'app/ui/molecules/objects/reactions';
import { patchCached, refreshLists, staleCached, withReaction } from 'app/lib/una-rs/actions';
import { discard, send as sendWrite, settled, useWaiting } from 'app/lib/una-rs/pending';
import { refreshMyGroups } from 'app/lib/una-rs/my-groups';
import { unaRsRequest } from 'app/lib/una-rs/http';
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

/**
 * Feature or stop featuring an item, for staff (UNA's "Feature" in an item's
 * menu): featured items fill Explore's showcases. `kind` says which una-rs
 * route: content (posts, events …) or a profile (a person, organization or group).
 */
export function FeatureToggle({ kind, id, featured: initial }: { kind: 'content' | 'profile'; id: string; featured: boolean }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const { currentUser } = useCurrentUser() as { currentUser: any };
    const [featured, setFeatured] = useState(initial);
    const [busy, setBusy] = useState(false);
    if (!currentUser?.staff) return null;
    const toggle = async () => {
        setBusy(true);
        const path = kind === 'content' ? `/content/${id}/featured` : `/profiles/${id}/featured`;
        const r = await unaRsRequest(`/api/v1${path}`, { method: featured ? 'DELETE' : 'PUT', body: featured ? undefined : {} });
        setBusy(false);
        if (r.status !== 204) return;
        setFeatured(!featured);
        // Showcases list what's featured.
        await refreshLists(qc, (e) => e.includes('featured'));
    };
    return (
        <NeoButton
            style="borderless"
            controlSize="small"
            image={<Icon icon={featured ? 'StarOff' : 'Star'} size={16} className="text-muted-foreground" />}
            accessibilityLabel={featured ? t('Unfeature') : t('Feature')}
            loading={busy}
            disabled={busy}
            onPress={() => void toggle()}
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
function Composer({ placeholder, submitLabel, onSend, onWritten, autoFocus, minLines = 1 }: {
    placeholder: string;
    submitLabel: string;
    onSend: (text: string) => Promise<string | null>;
    /** Whether there are words in the box, as that changes. */
    onWritten?: (written: boolean) => void;
    autoFocus?: boolean;
    minLines?: number;
}) {
    const [text, setText] = useState('');
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const written = !!text.trim();
    useEffect(() => onWritten?.(written), [onWritten, written]);
    const send = async () => {
        if (!written || busy) return;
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
                <NeoButton style="borderedProminent" controlSize="small" label={submitLabel} loading={busy} disabled={!written} onPress={() => void send()} />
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

/**
 * Writes a comment on an item, or a reply to a comment, and shows what waits to be sent from it. Once the viewer may
 * comment no more (`allowed`), the box stays while there are words in it, to keep them.
 */
export function CommentComposer({ targetId, parentId, onPosted, autoFocus, allowed = true }: {
    targetId: string;
    parentId?: string;
    allowed?: boolean;
    onPosted: (comment: Schema<'Comment'>) => void;
    autoFocus?: boolean;
}) {
    const { t } = useTranslation();
    const refusal = useRefusal();
    const [written, setWritten] = useState(false);
    if (!allowed && !written) return <WaitingWrites kind="comment" target={parentId ?? targetId} />;
    return (
        <View className="gap-2">
            <Composer
                onWritten={setWritten}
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
