/** Cards for una-rs list items, built on NEO's unit pieces and typed by the API. */
import { useTranslation } from 'react-i18next';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { UnitImage, UnitText, UnitTitle, UnitWrapper } from 'app/components/units/helpers';
import Html from 'app/ui/atoms/html';
import Image from 'app/ui/atoms/image';
import Link from 'app/ui/atoms/link';
import ElementTime from 'app/ui/atoms/time';
import Profile from 'app/ui/molecules/profile/profile';
import { paths, profileProps, unix, type Schema } from 'app/lib/una-rs/client';
import { RsAuthor, RsBadge, RsStats, mediaUrl, useCount } from './common';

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

/** A feed item: who posted or reposted it, and the item as its card says. */
export function ActivityCard({ item: activity }: { item: Schema<'Activity'> }) {
    const { t } = useTranslation();
    const object = activity.object;
    const href = paths.item(object.kind, object.id);
    const image = object.media.find((m) => m.kind === 'image');
    const body = object.card.body_html ? (
        <Html data={object.card.body_html} />
    ) : (
        !!object.card.text && <Text className="text-base text-foreground">{object.card.text}</Text>
    );
    return (
        <UnitWrapper data={{ id: activity.id, url: href }} module="bx_timeline" as="list" padding="p-4 gap-3" className="">
            <View className="flex-1 min-w-0 gap-3">
                {activity.verb === 'reposted' && activity.actor && (
                    <Text className="text-xs text-muted-foreground">{t('Reposted by {{name}}', { name: activity.actor.display_name })}</Text>
                )}
                <Row className="items-center gap-2">
                    <RsAuthor profile={object.author ?? (object.anonymous ? null : activity.actor)} at={object.published_at ?? activity.created_at} size="sm" />
                    {activity.pinned && <RsBadge>{t('Pinned')}</RsBadge>}
                </Row>
                {!!object.card.title && <UnitTitle title={object.card.title} skeleton={false} />}
                {body}
                {image && (
                    <View className="aspect-video w-full overflow-hidden rounded-xl bg-muted">
                        <Image src={mediaUrl(image)} alt="" view="cover" className="u-cover absolute" sizes="(max-width: 768px) 100vw, 640px" />
                    </View>
                )}
                <RsStats comments={object.stats.comments} reactions={object.stats.reactions} reposts={object.stats.reposts} />
            </View>
        </UnitWrapper>
    );
}

export function CommentItem({ item: comment }: { item: Schema<'Comment'> }) {
    const count = useCount();
    const author = profileProps(comment.author);
    return (
        <Row className="gap-3 py-2" style={{ paddingLeft: Math.min(comment.depth, 4) * 24 }}>
            <Profile {...author} displayType="unit_wo_info" displaySize="sm" />
            <View className="flex-1 min-w-0 gap-1">
                <View className="rounded-2xl bg-bubble px-3 py-2 gap-1">
                    <Row className="items-center gap-2">
                        {comment.author ? (
                            <Link href={author.url}>
                                <Text className="text-sm font-semibold text-foreground">{author.display_name}</Text>
                            </Link>
                        ) : (
                            <Text className="text-sm font-semibold text-muted-foreground">…</Text>
                        )}
                        <ElementTime ts={unix(comment.created_at)} addClassName="text-xs text-muted-foreground" />
                    </Row>
                    <Text className="text-sm text-foreground">{comment.body}</Text>
                </View>
                {comment.replies > 0 && (
                    <Text className="px-3 text-xs text-muted-foreground">{count(comment.replies, '{{count}} reply', '{{count}} replies')}</Text>
                )}
            </View>
        </Row>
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

export function NotificationItem({ item: n }: { item: Schema<'Notification'> }) {
    const { t } = useTranslation();
    const others = n.actors > 1 ? t(' and {{count}} others', { count: n.actors - 1 }) : '';
    return (
        <Row className={`items-center gap-3 px-3 py-2 ${n.read ? '' : 'bg-accent/40 rounded-xl'}`}>
            <Profile {...profileProps(n.actor)} displayType="unit_wo_info" displaySize="sm" />
            <View className="flex-1 min-w-0">
                <Text className="text-sm text-foreground">
                    {(n.actor?.display_name ?? t('Someone')) + others + ' · ' + t(n.kind)}
                </Text>
                <ElementTime ts={unix(n.updated_at)} addClassName="text-xs text-muted-foreground" />
            </View>
        </Row>
    );
}
