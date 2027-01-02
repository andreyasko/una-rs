/** Cards for una-rs list items, built on NEO's unit pieces and typed by the API. */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { UnitImage, UnitText, UnitTitle, UnitWrapper } from 'app/components/units/helpers';
import { Icon } from 'app/ui/atoms/icon';
import Image from 'app/ui/atoms/image';
import Link from 'app/ui/atoms/link';
import ElementTime from 'app/ui/atoms/time';
import Profile from 'app/ui/molecules/profile/profile';
import { removeCached, refreshLists } from 'app/lib/una-rs/actions';
import { paths, profileProps, rs, unix, type Schema } from 'app/lib/una-rs/client';
import { KIND_LABELS } from 'app/lib/una-rs/search';
import { useRsList } from 'app/lib/una-rs/use-list';
import { CommentComposer, ItemActions, ReactButton } from './actions';
import { RsLinks, RsPoll, RsVideos } from './attachments';
import { RsAuthor, RsBadge, RsGallery, RsHtml, eventWhen, mediaUrl, useCount } from './common';
import { RsFiles } from './media-items';
import { ItemMenu } from './item-menu';

export function PostCard({ item: post, index = 0 }: { item: Schema<'Post'>; index?: number }) {
    return (
        <UnitWrapper data={{ id: post.id, url: paths.post(post.id) }} module="bx_posts" padding="p-2 gap-3" className="">
            <View className="aspect-video flex-none rounded-lg overflow-hidden mb-auto w-full bg-accent">
                <UnitImage
                    skeleton={false}
                    skeletonClassName=""
                    view="cover"
                    image={post.cover ? { src: mediaUrl(post.cover) } : null}
                    alt={post.title}
                    className="u-cover absolute"
                    optimizedWidthCap={640}
                    priority={index === 0}
                />
            </View>
            <View className="flex-auto h-38 flex-col px-2 gap-y-3">
                <UnitTitle title={post.title} skeleton={false} />
                <UnitText skeleton={false} skeletonClassName="" text={post.summary} numberOfLines={3} className="min-h-0 text-secondary-foreground mt-2 mb-auto text-sm" />
                <RsAuthor profile={post.author} at={post.published_at ?? post.created_at} />
            </View>
        </UnitWrapper>
    );
}

export function DiscussionCard({ item: d }: { item: Schema<'Discussion'> }) {
    const { t } = useTranslation();
    const count = useCount();
    return (
        <UnitWrapper data={{ id: d.id, url: paths.discussion(d.id) }} module="bx_forum" as="list" padding="p-3 gap-3" className="">
            <View className="flex-1 min-w-0 gap-2">
                <Row className="items-center gap-2 flex-wrap">
                    {d.pinned && <RsBadge>{t('Pinned')}</RsBadge>}
                    {d.locked && <RsBadge>{t('Locked')}</RsBadge>}
                    {d.resolved && <RsBadge>{t('Resolved')}</RsBadge>}
                    <UnitTitle title={d.title} skeleton={false} />
                </Row>
                {!!d.excerpt && <UnitText skeleton={false} skeletonClassName="" text={d.excerpt} numberOfLines={2} className="text-sm text-secondary-foreground" />}
                <Row className="items-center gap-3">
                    <View className="flex-1 min-w-0">
                        <RsAuthor profile={d.author} at={d.created_at} />
                    </View>
                    <Row className="shrink-0 items-center gap-3">
                        <Text className="text-xs text-muted-foreground">{count(d.stats.replies, '{{count}} reply', '{{count}} replies')}</Text>
                        {d.stats.replies > 0 && <ElementTime ts={unix(d.last_activity_at)} addClassName="text-xs text-muted-foreground" />}
                    </Row>
                </Row>
            </View>
        </UnitWrapper>
    );
}

/**
 * A feed item: who posted or reposted it, the item as its card says, and what
 * the viewer can do with it. The text leads to the item's page, when it has one.
 */
/**
 * One activity in a feed. `full` is the feed post's own page: everything it
 * carries, and no link to itself.
 */
export function ActivityCard({ item: activity, index = 0, full = false }: { item: Schema<'Activity'>; index?: number; full?: boolean }) {
    const { t } = useTranslation();
    const object = activity.object;
    const [gone, setGone] = useState(false);
    if (gone) return null;
    const href = full ? '' : paths.item(object.kind, object.id);
    const image = object.media.find((m) => m.kind === 'image');
    const body = object.card.body_html ? (
        <RsHtml html={object.card.body_html} />
    ) : (
        !!object.card.text && <Text className="text-base text-foreground">{object.card.text}</Text>
    );
    const content = (
        <View className="gap-3">
            {!!object.card.title && <UnitTitle title={object.card.title} skeleton={false} />}
            {body}
        </View>
    );
    return (
        // As UNA's feed: 2px apart on phones, where the page shows through as a separator, 12px from tablets up.
        <UnitWrapper data={{ id: activity.id, url: '' }} module="bx_timeline" as="list" padding="p-4 gap-3" className="mb-0.5 sm:mb-3">
            <View className="flex-1 min-w-0 gap-3">
                {activity.verb === 'reposted' && activity.actor && (
                    <Text className="text-xs text-muted-foreground">{t('Reposted by {{name}}', { name: activity.actor.display_name })}</Text>
                )}
                <Row className="items-center gap-2">
                    <View className="flex-1 min-w-0">
                        {/* NEO's feed author size on UNA (feed-item-parts.js `Author`). */}
                        <RsAuthor profile={object.author ?? (object.anonymous ? null : activity.actor)} at={object.published_at ?? activity.created_at} size="base" />
                    </View>
                    {activity.pinned && <RsBadge>{t('Pinned')}</RsBadge>}
                    <ItemMenu activity={activity} onGone={() => setGone(true)} />
                </Row>
                {href ? <Link href={href}>{content}</Link> : content}
                {object.poll && <RsPoll poll={object.poll} />}
                {image && (
                    <View className="aspect-video w-full overflow-hidden rounded-xl bg-muted">
                        {/* The first cards are often above the fold, and their picture the page's largest paint. */}
                        <Image src={mediaUrl(image)} alt="" view="cover" className="u-cover absolute" priority={index < 3} sizes="(max-width: 768px) 100vw, 640px" />
                    </View>
                )}
                {full && <RsGallery media={object.media.filter((m) => m.id !== image?.id)} />}
                {(full || !image) && <RsVideos media={full ? object.media : object.media.slice(0, 1)} />}
                {(full || !image) && <RsLinks links={full ? object.links : object.links.slice(0, 1)} />}
                <RsFiles media={object.media} />
                <ItemActions id={object.id} viewer={object.viewer} stats={object.stats} href={href || undefined} activity={activity} />
            </View>
        </UnitWrapper>
    );
}

/** A comment with its actions and, on request, its replies. */
export function CommentItem({ item: comment }: { item: Schema<'Comment'> }) {
    const { t } = useTranslation();
    const count = useCount();
    const qc = useQueryClient();
    const author = profileProps(comment.author);
    const viewer = comment.viewer;
    const [replying, setReplying] = useState(false);
    const [showReplies, setShowReplies] = useState(false);
    const [replies, setReplies] = useState(comment.replies);
    const [gone, setGone] = useState(false);
    const [emptied, setEmptied] = useState(!!comment.deleted);
    if (gone) return null;
    const remove = async () => {
        const { error } = await rs().DELETE('/api/v1/comments/{id}', { params: { path: { id: comment.id } } });
        if (error) return;
        // una-rs keeps the place of one with replies, with no words and no author.
        if (replies > 0) return setEmptied(true);
        setGone(true);
        removeCached(qc, comment.id);
    };
    return (
        <View style={{ paddingLeft: Math.min(comment.depth, 4) * 24 }}>
            <Row className="gap-3 py-2">
                <Profile {...(emptied ? profileProps(null) : author)} displayType="unit_wo_info" displaySize="sm" />
                <View className="flex-1 min-w-0 gap-1">
                    <View className="rounded-2xl bg-bubble px-3 py-2 gap-1">
                        <Row className="items-center gap-2">
                            {comment.author && !emptied ? (
                                <Link href={author.url}>
                                    <Text className="text-sm font-semibold text-foreground">{author.display_name}</Text>
                                </Link>
                            ) : (
                                <Text className="text-sm font-semibold text-muted-foreground">…</Text>
                            )}
                            <ElementTime ts={unix(comment.created_at)} addClassName="text-xs text-muted-foreground" />
                        </Row>
                        <Text className={'text-sm ' + (emptied ? 'text-muted-foreground' : 'text-foreground')}>{emptied ? t('Deleted comment') : comment.body}</Text>
                    </View>
                    <Row className="items-center gap-1 flex-wrap">
                        {viewer && <ReactButton id={comment.id} viewer={viewer} />}
                        {viewer?.can_comment && (
                            <NeoButton style="borderless" controlSize="small" label={t('Reply')} onPress={() => setReplying(!replying)} />
                        )}
                        {replies > 0 && (
                            <NeoButton
                                style="borderless"
                                controlSize="small"
                                label={showReplies ? t('Hide replies') : count(replies, 'View {{count}} reply', 'View {{count}} replies')}
                                onPress={() => setShowReplies(!showReplies)}
                            />
                        )}
                        {viewer?.can_delete && !emptied && (
                            <NeoButton style="borderless" controlSize="small" role="destructive" label={t('Delete')} onPress={() => void remove()} />
                        )}
                    </Row>
                    {replying && (
                        <CommentComposer
                            targetId={comment.target_id}
                            parentId={comment.id}
                            autoFocus
                            onPosted={() => {
                                setReplying(false);
                                setReplies(replies + 1);
                                setShowReplies(true);
                                void refreshLists(qc, (e) => e.includes(`/comments/${comment.id}/replies`));
                            }}
                        />
                    )}
                </View>
            </Row>
            {showReplies && <Replies parentId={comment.id} />}
        </View>
    );
}

/** Replies to one comment, oldest first, a page at a time. */
function Replies({ parentId }: { parentId: string }) {
    const { t } = useTranslation();
    const list = useRsList<Schema<'Comment'>>(`/api/v1/comments/${parentId}/replies?limit=20`, null);
    return (
        <View>
            {list.items.map((reply) => (
                <CommentItem key={reply.id} item={reply} />
            ))}
            {list.hasMore && (
                <NeoButton style="borderless" controlSize="small" label={t('More replies')} loading={list.loadingMore} onPress={list.loadMore} />
            )}
        </View>
    );
}

export function ProfileCard({ item: profile }: { item: Schema<'Profile'> }) {
    return (
        <UnitWrapper data={{ id: profile.id, url: paths.profile(profile.id) }} module="bx_persons" padding="p-3 gap-3" className="">
            <Row className="items-center gap-3">
                <Profile {...profileProps(profile)} displayType="unit_wo_info" displaySize="lg" />
                <View className="flex-1 min-w-0">
                    <UnitTitle title={profile.display_name} skeleton={false} />
                    {!!profile.handle && <Text className="text-xs text-muted-foreground">@{profile.handle}</Text>}
                </View>
            </Row>
            {!!profile.about && <UnitText skeleton={false} skeletonClassName="" text={profile.about} numberOfLines={2} className="text-sm text-secondary-foreground" />}
        </UnitWrapper>
    );
}

/** An event in a list, as UNA's event unit: its cover with the date on it, the title, when and where. */
export function EventCard({ item: event, index = 0 }: { item: Schema<'Event'>; index?: number }) {
    const { t, i18n } = useTranslation();
    const count = useCount();
    const when = eventWhen(event, i18n.language || 'en');
    return (
        <UnitWrapper data={{ id: event.id, url: paths.event(event.id) }} module="bx_events" padding="p-2 gap-3" className="">
            <View className="aspect-video flex-none rounded-lg overflow-hidden mb-auto w-full bg-accent">
                <UnitImage
                    skeleton={false}
                    skeletonClassName=""
                    view="cover"
                    image={event.cover ? { src: mediaUrl(event.cover) } : null}
                    alt={event.title}
                    className="u-cover absolute"
                    optimizedWidthCap={640}
                    priority={index === 0}
                />
                <View className="absolute left-2 top-2 items-center rounded-lg bg-card px-2.5 py-1 shadow-sm">
                    <Text className="text-xs font-medium uppercase text-destructive-text">{when.month}</Text>
                    <Text className="text-lg font-semibold leading-6 text-foreground">{when.day}</Text>
                </View>
            </View>
            <View className="flex-auto flex-col px-2 gap-y-1.5">
                <UnitTitle title={event.title} skeleton={false} />
                <Text className="text-sm text-secondary-foreground" numberOfLines={1}>{when.full}</Text>
                {!!event.location && <Text className="text-sm text-muted-foreground" numberOfLines={1}>{event.location}</Text>}
                <Text className="text-xs text-muted-foreground">
                    {event.capacity ? t('{{going}} of {{capacity}} going', { going: event.going_count, capacity: event.capacity }) : count(event.going_count, '{{count}} going', '{{count}} going')}
                </Text>
            </View>
        </UnitWrapper>
    );
}

/** Someone who answered an event: their profile and whether they're going. */
export function AttendeeItem({ item }: { item: Schema<'EventAttendee'> }) {
    const { t } = useTranslation();
    return (
        <UnitWrapper data={{ id: item.profile.id, url: paths.profile(item.profile.id) }} module="bx_persons" as="list" padding="p-3 gap-3" className="">
            <Row className="items-center gap-3">
                <Profile {...profileProps(item.profile)} displayType="unit_wo_info" displaySize="md" />
                <View className="flex-1 min-w-0">
                    <UnitTitle title={item.profile.display_name} skeleton={false} />
                </View>
                <RsBadge>{item.status === 'going' ? t('Going') : t('Maybe')}</RsBadge>
            </Row>
        </UnitWrapper>
    );
}

/** A found item: its kind, title and text, and who posted it. */
export function HitCard({ item: hit }: { item: Schema<'Hit'> }) {
    const { t } = useTranslation();
    const href = paths.item(hit.kind, hit.id);
    const label = KIND_LABELS[hit.kind];
    const body = (
        <View className="gap-1">
            {!!label && <Text className="text-xs text-muted-foreground">{t(label)}</Text>}
            {!!hit.card.title && <UnitTitle title={hit.card.title} skeleton={false} />}
            {!!hit.card.text && <UnitText skeleton={false} skeletonClassName="" text={hit.card.text} numberOfLines={3} className="text-sm text-secondary-foreground" />}
        </View>
    );
    return (
        <UnitWrapper data={{ id: hit.id, url: '' }} module="bx_timeline" as="list" padding="p-4 gap-3" className="mb-0.5 sm:mb-3">
            <View className="flex-1 min-w-0 gap-3">
                <RsAuthor profile={hit.author ?? null} at={hit.published_at ?? undefined} size="sm" />
                {href ? <Link href={href}>{body}</Link> : body}
            </View>
        </UnitWrapper>
    );
}

export function GroupCard({ item: group }: { item: Schema<'Group'> }) {
    const count = useCount();
    return (
        <UnitWrapper data={{ id: group.id, url: paths.group(group.id) }} module="bx_groups" padding="p-3 gap-3" className="">
            <Row className="items-center gap-3">
                <Profile id={group.id} display_name={group.display_name} url={paths.group(group.id)} url_avatar="" displayType="unit_wo_info" displaySize="lg" />
                <View className="flex-1 min-w-0">
                    <UnitTitle title={group.display_name} skeleton={false} />
                    <Text className="text-xs text-muted-foreground">{count(group.member_count, '{{count}} member', '{{count}} members')}</Text>
                </View>
            </Row>
            {!!group.about && <UnitText skeleton={false} skeletonClassName="" text={group.about} numberOfLines={2} className="text-sm text-secondary-foreground" />}
        </UnitWrapper>
    );
}

/**
 * What happened, after the actor's name, by notification kind. Typed by the
 * server's kinds, so a new one fails the type check until it has words.
 */
/** Notices of the site's own, which name nobody: whole sentences. */
const SITE_NOTICES = {
    'payments.charge_failed': "A payment for your subscription didn't go through",
    'payments.renewal_ahead': 'Your subscription will soon be charged',
} satisfies Partial<Record<Schema<'Notification'>['kind'], string>>;

const NOTICES: Record<Exclude<Schema<'Notification'>['kind'], keyof typeof SITE_NOTICES>, string> = {
    'graph.followed': 'followed you',
    'graph.friend_requested': 'wants to be friends',
    'graph.befriended': 'accepted your friend request',
    'invites.joined': 'joined with your invitation',
    'social.reacted': 'reacted to your post',
    'social.mentioned': 'mentioned you',
    'social.comment': 'commented on your post',
    'social.reply': 'replied to your comment',
    'groups.invited': 'invited you to a group',
    'groups.join_requested': 'asked to join your group',
    'groups.approved': 'let you into the group',
    'timeline.reposted': 'reposted your post',
    'discussions.reply': 'replied in a discussion you follow',
    'threads.reply': 'replied in a thread you follow',
    'threads.started': 'started a thread in a channel you follow',
};

export function NotificationItem({ item: n }: { item: Schema<'Notification'> }) {
    const { t } = useTranslation();
    const others = n.actors > 1 ? t(' and {{count}} others', { count: n.actors - 1 }) : '';
    const site = (SITE_NOTICES as Record<string, string | undefined>)[n.kind];
    return (
        <Row className={`items-center gap-3 px-3 py-2 ${n.read ? '' : 'bg-accent/40 rounded-xl'}`}>
            <Profile {...profileProps(n.actor)} displayType="unit_wo_info" displaySize="sm" />
            <View className="flex-1 min-w-0">
                <Text className="text-sm text-foreground">
                    {site ? t(site) : (n.actor?.display_name ?? t('Someone')) + others + ' ' + t((NOTICES as Record<string, string | undefined>)[n.kind] ?? 'sent you a notification')}
                </Text>
                <ElementTime ts={unix(n.updated_at)} addClassName="text-xs text-muted-foreground" />
            </View>
        </Row>
    );
}

const INVITE_STATUS: Record<Schema<'InviteStatus'>, string> = {
    pending: 'Waiting',
    joined: 'Joined',
    expired: 'Expired',
    revoked: 'Revoked',
};

/** An invitation the viewer sent, which they can revoke while it's unused. */
export function InviteItem({ item: invite }: { item: Schema<'Invite'> }) {
    const { t } = useTranslation();
    const [status, setStatus] = useState(invite.status);
    const revoke = async () => {
        const { error } = await rs().DELETE('/api/v1/invites/{id}', { params: { path: { id: invite.id } } });
        if (!error) setStatus('revoked');
    };
    return (
        <Row className="items-center gap-3 px-3 py-2">
            <Icon icon={invite.email ? 'Mail' : 'Link'} size={18} className="text-muted-foreground" />
            <View className="flex-1 min-w-0">
                <Text className="text-sm text-foreground" numberOfLines={1}>{invite.email ?? t('Shared link')}</Text>
                <ElementTime ts={unix(invite.created_at)} addClassName="text-xs text-muted-foreground" />
            </View>
            <RsBadge>{t(INVITE_STATUS[status])}</RsBadge>
            {status === 'pending' && (
                <NeoButton style="borderless" controlSize="small" role="destructive" label={t('Revoke')} onPress={() => void revoke()} />
            )}
        </Row>
    );
}
