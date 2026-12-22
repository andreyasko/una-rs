/** Full views of one una-rs item, and the layout module's own blocks. */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { H1, Text } from 'app/design/typography';
import { Pressable, Row, View } from 'app/design/view';
import { useListAddress } from 'app/lib/una-rs/list-address';
import { Icon } from 'app/ui/atoms/icon';
import Image from 'app/ui/atoms/image';
import Link from 'app/ui/atoms/link';
import Profile from 'app/ui/molecules/profile/profile';
import { imageUrl, paths, profileProps, type BlockData } from 'app/lib/una-rs/client';
import { lucide } from 'app/lib/una-rs/icons';
import { useCurrentUser } from 'app/context/user';
import { EditLink, FeatureToggle, FollowBar, ItemActions, JoinButton, RsvpButtons, SubscribeButton } from './actions';
import { RsLinks, RsPoll, RsVideos } from './attachments';
import { RsAuthor, RsBadge, RsGallery, RsHtml, eventWhen, mediaUrl, useCount } from './common';

export function PostView({ data: post }: { data: BlockData['posts.view'] }) {
    const { t } = useTranslation();
    return (
        <View className="gap-5">
            {post.cover && (
                <View className="aspect-video w-full overflow-hidden rounded-2xl bg-muted">
                    <Image src={mediaUrl(post.cover, 'large')} alt="" view="cover" className="u-cover absolute" priority sizes="(max-width: 768px) 100vw, 768px" />
                </View>
            )}
            <H1>{post.title}</H1>
            <Row className="items-center gap-3">
                <View className="flex-1 min-w-0">
                    <RsAuthor profile={post.author} at={post.published_at ?? post.created_at} size="sm" />
                </View>
                <Row className="shrink-0 items-center gap-2">
                    <FeatureToggle kind="content" id={post.id} featured={post.featured} />
                    {post.reading_minutes > 0 && <Text className="text-xs text-muted-foreground">{t('{{count}} min read', { count: post.reading_minutes })}</Text>}
                    {post.category && <RsBadge>{post.category.name}</RsBadge>}
                </Row>
            </Row>
            {!!post.body_html && <RsHtml html={post.body_html} />}
            {post.poll && <RsPoll poll={post.poll} />}
            <RsGallery media={post.media} />
            <RsVideos media={post.media} />
            <RsLinks links={post.links} />
            <ItemActions id={post.id} viewer={post.viewer} stats={post.stats} edit={paths.edit(paths.post(post.id))} />
        </View>
    );
}

/** An event's page: when and where, who's going, and Going / Maybe. */
export function EventView({ data }: { data: BlockData['events.view'] }) {
    const { t, i18n } = useTranslation();
    const [event, setEvent] = useState(data);
    const count = useCount();
    const when = eventWhen(event, i18n.language || 'en');
    const going = event.capacity
        ? t('{{going}} of {{capacity}} going', { going: event.going_count, capacity: event.capacity })
        : count(event.going_count, '{{count}} going', '{{count}} going');
    return (
        <View className="gap-5">
            {event.cover && (
                <View className="aspect-video w-full overflow-hidden rounded-2xl bg-muted">
                    <Image src={mediaUrl(event.cover, 'large')} alt="" view="cover" className="u-cover absolute" priority sizes="(max-width: 768px) 100vw, 768px" />
                </View>
            )}
            <H1>{event.title}</H1>
            <View className="gap-2">
                <Row className="items-center gap-2">
                    <Icon icon="Calendar" size={16} className="text-muted-foreground" />
                    <Text className="text-base text-foreground">{when.full}</Text>
                </Row>
                {!!event.location && (
                    <Row className="items-center gap-2">
                        <Icon icon="MapPin" size={16} className="text-muted-foreground" />
                        <Text className="text-base text-foreground">{event.location}</Text>
                    </Row>
                )}
                {!!event.online_url && (
                    <Row className="items-center gap-2">
                        <Icon icon="Video" size={16} className="text-muted-foreground" />
                        <Link href={event.online_url}>
                            <Text className="text-base text-accent-foreground">{t('Join online')}</Text>
                        </Link>
                    </Row>
                )}
                <Row className="items-center gap-2">
                    <Icon icon="Users" size={16} className="text-muted-foreground" />
                    <Text className="text-base text-foreground">{going}</Text>
                </Row>
            </View>
            <Row className="items-center gap-2">
                <View className="flex-1">
                    <RsvpButtons event={event} onChange={setEvent} />
                </View>
                <FeatureToggle kind="content" id={event.id} featured={event.featured} />
            </Row>
            <RsAuthor profile={event.author} at={event.published_at ?? event.created_at} size="sm" />
            {!!event.body_html && <RsHtml html={event.body_html} />}
            <RsGallery media={event.media.filter((m) => m.id !== event.cover?.id)} />
            <ItemActions id={event.id} viewer={event.viewer} stats={event.stats} edit={paths.edit(paths.event(event.id))} />
        </View>
    );
}

export function DiscussionView({ data: d }: { data: BlockData['discussions.view'] }) {
    const { t } = useTranslation();
    const count = useCount();
    return (
        <View className="gap-4">
            <Row className="items-center gap-2 flex-wrap">
                {d.pinned && <RsBadge>{t('Pinned')}</RsBadge>}
                {d.locked && <RsBadge>{t('Locked')}</RsBadge>}
                {d.resolved && <RsBadge>{t('Resolved')}</RsBadge>}
                {d.category && <RsBadge>{d.category.name}</RsBadge>}
            </Row>
            <H1>{d.title}</H1>
            <Row className="items-center gap-3">
                <View className="flex-1 min-w-0">
                    <RsAuthor profile={d.author} at={d.created_at} size="sm" />
                </View>
                <Text className="shrink-0 text-xs text-muted-foreground">{count(d.stats.replies, '{{count}} reply', '{{count}} replies')}</Text>
            </Row>
            {!!d.body_html && <RsHtml html={d.body_html} />}
            {d.poll && <RsPoll poll={d.poll} />}
            <RsLinks links={d.links} />
            <Row className="items-center gap-2">
                <View className="flex-1 min-w-0">
                    <ItemActions
                        id={d.id}
                        viewer={d.viewer}
                        stats={{ reactions: d.stats.reactions, comments: d.stats.replies }}
                        edit={paths.edit(paths.discussion(d.id))}
                    />
                </View>
                {d.viewer && <SubscribeButton id={d.id} subscribed={d.viewer.subscribed} />}
            </Row>
        </View>
    );
}

export function ProfileView({ data: profile }: { data: BlockData['identity.profile'] }) {
    const { currentUser } = useCurrentUser();
    const mine = !!currentUser && String(currentUser.id) === profile.id;
    return (
        <View className="gap-4">
            {profile.cover && (
                <View className="aspect-[3/1] w-full overflow-hidden rounded-2xl bg-muted">
                    <Image src={imageUrl(profile.cover, 'large')} alt="" view="cover" className="u-cover absolute" priority sizes="(max-width: 768px) 100vw, 960px" />
                </View>
            )}
            <Row className="items-center gap-4">
                <Profile {...profileProps(profile)} displayType="unit_wo_info" displaySize="3xl" showLinks={false} />
                <View className="flex-1 min-w-0">
                    <H1>{profile.display_name}</H1>
                    {!!profile.handle && <Text className="text-sm text-muted-foreground">@{profile.handle}</Text>}
                </View>
                <FeatureToggle kind="profile" id={profile.id} featured={profile.featured} />
                {mine && <EditLink href={paths.edit(paths.profile(profile.id))} />}
            </Row>
            <FollowBar profileId={profile.id} />
            {!!profile.about && <Text className="text-base text-foreground">{profile.about}</Text>}
        </View>
    );
}

export function GroupView({ data: group }: { data: BlockData['groups.view'] }) {
    const { t } = useTranslation();
    const count = useCount();
    // Members joined or left here since the page loaded; only active members count.
    const [joined, setJoined] = useState(0);
    const members = group.member_count + joined;
    const onMembership = (before: string | null, after: string | null) =>
        setJoined((n) => n + (after === 'active' ? 1 : 0) - (before === 'active' ? 1 : 0));
    return (
        <View className="gap-3">
            <Row className="items-center gap-4">
                <Profile id={group.id} display_name={group.display_name} url={paths.group(group.id)} url_avatar="" displayType="unit_wo_info" displaySize="3xl" showLinks={false} />
                <View className="flex-1 min-w-0 gap-1">
                    <H1>{group.display_name}</H1>
                    <Row className="items-center gap-2 flex-wrap">
                        <Text className="text-sm text-muted-foreground">{count(members, '{{count}} member', '{{count}} members')}</Text>
                        <RsBadge>{t(group.visibility)}</RsBadge>
                        {group.viewer?.status === 'active' && <RsBadge>{t('Member')}</RsBadge>}
                    </Row>
                </View>
            </Row>
            <Row className="items-center gap-2">
                <JoinButton group={group} onChange={onMembership} />
                {group.viewer?.can_edit && <EditLink href={paths.edit(paths.group(group.id))} />}
                <FeatureToggle kind="profile" id={group.id} featured={group.featured} />
            </Row>
            {!!group.about && <Text className="text-base text-foreground">{group.about}</Text>}
        </View>
    );
}

/** A text block in the viewer's language (`pt-BR`, then `pt`), or its default body. */
export function TextView({ data }: { data: BlockData['layout.text'] }) {
    const { i18n } = useTranslation();
    const translations: Record<string, string> = data.translations ?? {};
    const lang = i18n.language || '';
    const html = translations[lang] ?? translations[lang.split('-')[0] ?? ''] ?? data.body_html;
    return <RsHtml html={html} />;
}

/** A layout menu block: its links, one per row, with Lucide icons. */
export function MenuView({ data: items }: { data: BlockData['layout.menu'] }) {
    return (
        <View className="gap-0.5">
            {items.map((item) => {
                const href = item.target.type === 'route' ? item.target.path : item.target.type === 'url' ? item.target.href : '';
                if (!href) return null;
                return (
                    <Link key={item.id} href={href} className="rounded-lg px-2 py-2 web:hover:bg-button-hover">
                        <Row className="items-center gap-3">
                            {!!item.icon && <Icon icon={lucide(item.icon)} size={18} className="text-muted-foreground" />}
                            <Text className="text-sm text-foreground">{item.label}</Text>
                        </Row>
                    </Link>
                );
            })}
        </View>
    );
}

/**
 * The discussion categories, as links that filter the discussions list: on
 * the page `target` names (this one when it shows the list, else the list's
 * own), with the category added to the query. Nothing when there are none.
 */
/** The words for all of a module's list, beside its categories. */
const ALL_OF: Record<string, string> = { discussions: 'All discussions', posts: 'All posts' };

/**
 * A list's categories (`discussions.categories`, `posts.categories`): links to the page that holds
 * the list (`target`), each with its `?category=`. On that page they keep the order chosen there.
 */
export function CategoriesView({ kind, data: categories, target }: { kind: string; data: { id: string; name: string; parent_id?: string | null; count: number; count_more: boolean }[]; target?: string | null }) {
    const { t } = useTranslation();
    const address = useListAddress();
    if (categories.length === 0) return null;
    const module = kind.split('.')[0] ?? 'discussions';
    const base = target || `/${module}`;
    const sort = address.path === base ? address.search.get('sort') : null;
    const href = (id: string) => {
        const search = new URLSearchParams();
        if (sort) search.set('sort', sort);
        if (id) search.set('category', id);
        const query = search.toString();
        return query ? `${base}?${query}` : base;
    };
    const rows = [{ id: '', name: t(ALL_OF[module] ?? 'All discussions'), parent_id: null as string | null, count: 0, count_more: false }, ...categories];
    const chosen = address.path === base ? (address.search.get('category') ?? '') : null;
    const label = (c: (typeof rows)[number]) => (
        <Text className={`text-sm ${c.id === chosen ? 'font-semibold text-foreground' : 'text-foreground'}`} style={{ paddingLeft: c.parent_id ? 16 : 0 }}>
            {c.name}
            {/* How many it holds, a plus when there are more. */}
            {c.count > 0 && <Text className="text-xs text-muted-foreground">{`  ${c.count}${c.count_more ? '+' : ''}`}</Text>}
        </Text>
    );
    const rowClass = 'rounded-lg px-2 py-1.5 web:hover:bg-button-hover';
    return (
        <View className="gap-0.5">
            {rows.map((c) =>
                // On the list's own page a category swaps the list in place, as an order does; elsewhere it opens that page.
                chosen !== null ? (
                    <Pressable key={c.id || 'all'} className={rowClass} accessibilityRole="link" accessibilityState={{ selected: c.id === chosen }} onPress={() => c.id !== chosen && address.go(href(c.id))}>
                        {label(c)}
                    </Pressable>
                ) : (
                    <Link key={c.id || 'all'} href={href(c.id)} className={rowClass}>
                        {label(c)}
                    </Link>
                ),
            )}
        </View>
    );
}

export function ParticipantsView({ data: participants }: { data: BlockData['discussions.participants'] }) {
    const count = useCount();
    return (
        <View className="gap-2">
            {participants.map((p) => (
                <Row key={p.profile.id} className="items-center justify-between gap-2">
                    <RsAuthor profile={p.profile}>
                        <Text className="text-xs text-muted-foreground">{count(p.replies, '{{count}} reply', '{{count}} replies')}</Text>
                    </RsAuthor>
                </Row>
            ))}
        </View>
    );
}
