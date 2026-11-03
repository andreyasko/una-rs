/** What a viewer can do on una-rs items: react, save, repost, comment, follow, join, subscribe. */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { InputMulti, NeoButton, NeoButtonLink } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { useCurrentUser } from 'app/context/user';
import { Icon } from 'app/ui/atoms/icon';
import { rs, type Schema } from 'app/lib/una-rs/client';
import { patchCached, refreshLists, textToHtml, withReaction } from 'app/lib/una-rs/actions';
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

const REACTION = 'like';

/** Like and unlike, with the count. Rolls back when una-rs refuses. */
export function ReactButton({ id, viewer, count }: { id: string; viewer: ItemViewer; count?: number }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const [state, setState] = useSynced({ reaction: viewer.reaction ?? null, count: count ?? 0 });
    const toggle = async () => {
        const before = state;
        const next = state.reaction ? null : REACTION;
        setState({ reaction: next, count: Math.max(0, state.count + (next ? 1 : -1)) });
        const path = { params: { path: { id } } };
        const { error } = next
            ? await rs().PUT('/api/v1/content/{id}/reaction', { ...path, body: { kind: next } })
            : await rs().DELETE('/api/v1/content/{id}/reaction', path);
        if (error) return setState(before);
        patchCached(qc, id, (item) => withReaction(item, next));
    };
    const on = !!state.reaction;
    return (
        <NeoButton
            style="borderless"
            controlSize="small"
            disabled={!viewer.can_react}
            selected={on}
            image={<Icon icon="Heart" size={16} fill={on ? 'currentColor' : 'none'} className={on ? 'text-red-500' : 'text-muted-foreground'} />}
            label={count !== undefined && state.count > 0 ? String(state.count) : undefined}
            accessibilityLabel={on ? t('Remove like') : t('Like')}
            sound={{ cue: 'toggle', group: 'reactions' }}
            onPress={() => void toggle()}
        />
    );
}

export function FavoriteButton({ id, viewer }: { id: string; viewer: ItemViewer }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const [saved, setSaved] = useSynced(viewer.favorited);
    const toggle = async () => {
        const next = !saved;
        setSaved(next);
        const path = { params: { path: { id } } };
        const { error } = next
            ? await rs().PUT('/api/v1/content/{id}/favorite', path)
            : await rs().DELETE('/api/v1/content/{id}/favorite', path);
        if (error) return setSaved(!next);
        patchCached(qc, id, (item) => ({ ...item, viewer: item.viewer && { ...item.viewer, favorited: next } }));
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
        const { error } = await rs().POST('/api/v1/activities/{id}/repost', { params: { path: { id: activity.id } } });
        if (error) return setState(before);
        patchCached(qc, activity.id, (a) => ({ ...a, viewer: a.viewer && { ...a.viewer, reposted: true } }));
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
                {!!error && <Text role="alert" className="flex-1 text-sm text-destructive">{error}</Text>}
                <NeoButton style="borderedProminent" controlSize="small" label={submitLabel} loading={busy} disabled={!text.trim()} onPress={() => void send()} />
            </Row>
        </View>
    );
}

/** Why a change was refused, in a sentence; codes come from una-rs. */
function useRefusal() {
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
        <Composer
            placeholder={parentId ? t('Write a reply') : t('Write a comment')}
            submitLabel={parentId ? t('Reply') : t('Comment')}
            autoFocus={autoFocus}
            onSend={async (body) => {
                const { data, error } = await rs().POST('/api/v1/content/{id}/comments', {
                    params: { path: { id: targetId } },
                    body: { body: body.trim(), parent_id: parentId ?? null },
                });
                if (error || !data) return refusal(error);
                onPosted(data);
                return null;
            }}
        />
    );
}

/** Posts to the viewer's own timeline; feeds that show it refresh. */
export function FeedComposer() {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const refusal = useRefusal();
    return (
        <View className="rounded-2xl bg-card p-3 shadow-card-outline dark:shadow-card-outline-deep">
            <Composer
                placeholder={t("What's on your mind?")}
                submitLabel={t('Post')}
                minLines={2}
                onSend={async (text) => {
                    const { error } = await rs().POST('/api/v1/feed-posts', { body: { body_html: textToHtml(text) } });
                    if (error) return refusal(error);
                    await refreshLists(qc, (e) => e.includes('/feeds/') || e.includes('/timeline'));
                    return null;
                }}
            />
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
        const path = { params: { path: { id: profileId } } };
        const { error } = next
            ? await rs().POST('/api/v1/profiles/{id}/follow', path)
            : await rs().DELETE('/api/v1/profiles/{id}/follow', path);
        if (error) {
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
    const [status, setStatus] = useSynced<string | null>(group.viewer?.status ?? null);
    const [error, setError] = useState(false);
    if (!currentUser) return null;
    if (status === 'banned' || status === 'invited' || group.viewer?.role === 'owner') return null;
    if (!status && group.join_policy === 'invite') return null;
    const path = { params: { path: { id: group.id } } };
    const join = async () => {
        setError(false);
        const { data, error: refused } = await rs().POST('/api/v1/groups/{id}/membership', { ...path, body: {} });
        if (refused || !data) return setError(true);
        onChange?.(status, data.status);
        setStatus(data.status);
    };
    const leave = async () => {
        setError(false);
        const { error: refused } = await rs().DELETE('/api/v1/groups/{id}/membership', path);
        if (refused) return setError(true);
        onChange?.(status, null);
        setStatus(null);
    };
    const label = status === 'active' ? t('Leave') : status === 'pending' ? t('Cancel request') : group.join_policy === 'approval' ? t('Ask to join') : t('Join');
    return (
        <Row className="items-center gap-2">
            <NeoButton style={status ? 'bordered' : 'borderedProminent'} controlSize="small" label={label} onPress={() => void (status ? leave() : join())} />
            {status === 'pending' && <Text className="text-xs text-muted-foreground">{t('Waiting for approval')}</Text>}
            {error && <Text role="alert" className="text-xs text-destructive">{t("That didn't go through. Try again.")}</Text>}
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
        const path = { params: { path: { id } } };
        const { error } = next
            ? await rs().PUT('/api/v1/discussions/{id}/subscription', path)
            : await rs().DELETE('/api/v1/discussions/{id}/subscription', path);
        if (error) setOn(!next);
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
