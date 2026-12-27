/**
 * The `una_rs_block` element: one block of a una-rs page, drawn by the
 * component for its kind. Data is typed per kind by the generated client.
 */
import { useEffect, useState, type ComponentType } from 'react';
import { isWeb } from 'app/lib/util';
import { useTranslation } from 'react-i18next';
import { useQueryClient } from '@tanstack/react-query';
import { BlockWrapper as JsBlockWrapper } from 'app/components/block-wrapper';
import { useCurrentUser } from 'app/context/user';
import { Input, NeoButton } from 'app/design/controls';
import { Text } from 'app/design/typography';
import { Row, View } from 'app/design/view';
import { useRouter } from 'app/lib/hooks/router';
import Link from 'app/ui/atoms/link';
import { refreshLists } from 'app/lib/una-rs/actions';
import { useMyGroups } from 'app/lib/una-rs/my-groups';
import { layoutForList } from 'app/customization/functions';
import { rs, type BlockData, type BlockKind, type Page, type TypedBlock } from 'app/lib/una-rs/client';
import type { PreviewBlock } from 'app/lib/una-rs/samples';
import { CommentComposer } from './actions';
import { FeedPostTrigger } from './feed-trigger';
import { lazyComponent } from 'app/lib/lazy-component';
import { useCatalog } from 'app/lib/una-rs/use-catalog';
import { lucide } from 'app/lib/una-rs/page';
import { AgentChat } from './agent-chat';
import { ActivityCard, AttendeeItem, CommentItem, DiscussionCard, EventCard, GroupCard, HitCard, InviteItem, NotificationItem, PostCard, ProfileCard } from './cards';
import { SessionsView } from './sessions';
import { NotificationSettingsView } from './notification-settings';
import { FormBlock } from './form';
import { ProfileInfoView } from './profile-info';
import { IntroView } from './intro';
import { RsListBlock, RsShowcaseRow } from './list-block';
import { OrderChips } from './order-chips';
import { BlockTitle } from 'app/ui/molecules/page/page-block';
import { AlbumCard, AlbumView, FileItemCard, FileItemView } from './media-items';
import {
    CategoriesView,
    DiscussionView,
    EventView,
    GroupView,
    MenuView,
    ParticipantsView,
    PostView,
    ProfileView,
    TextView,
} from './views';

/** NEO's block surface; it takes the props `Block` hands every element. */
const BlockWrapper = JsBlockWrapper as ComponentType<Record<string, any>>;

type Paged<K extends BlockKind> = BlockData[K] extends { items: (infer T)[] } ? T : never;

/** A list block's card and its item width (NEO's list presets, by UNA module name). */
function list<K extends BlockKind>(Card: ComponentType<{ item: Paged<K>; index?: number }>, preset: string, empty?: string) {
    return function ListKind({ block }: { block: TypedBlock<K> }) {
        if (!block.endpoint) return null;
        // One person's items beside their profile: nothing to say when there are none.
        const first = block.data as Page<{ id: string }> | null | undefined;
        if (/[?&]author=/.test(block.endpoint) && first && !first.items.length) return null;
        // A showcase (Studio's "view: row", as UNA's): the first items in one row, a link to the rest.
        if (block.design?.view === 'row') {
            return (
                <RsShowcaseRow
                    id={block.id}
                    title={block.title}
                    first={first}
                    layout={preset === 'w-full' ? 'w-full' : layoutForList(preset)}
                    Card={Card as ComponentType<{ item: { id: string }; index?: number }>}
                    moreUrl={block.design.more_path ?? undefined}
                />
            );
        }
        return (
            <View className="w-full gap-2">
                <OrderChips block={block} />
                <RsListBlock
                    // A new order or category is a new list: it starts from its own first page.
                    key={block.endpoint}
                    endpoint={block.endpoint}
                    first={block.data as Page<{ id: string }> | null | undefined}
                    title={block.title}
                    layout={preset === 'w-full' ? 'w-full' : layoutForList(preset)}
                    Card={Card as ComponentType<{ item: { id: string }; index?: number }>}
                    empty={empty}
                />
            </View>
        );
    };
}

/** Comments on an item, with a box to add one (or a way to sign in). */
function CommentsBlock({ block }: { block: TypedBlock<'social.comments'> }) {
    const { t } = useTranslation();
    const qc = useQueryClient();
    const { currentUser } = useCurrentUser();
    const Comments = COMMENTS_LIST;
    const target = block.endpoint?.match(/\/content\/([^/?]+)\/comments/)?.[1];
    return (
        <View className="gap-3">
            {target &&
                (currentUser ? (
                    currentUser.can_comment !== false && (
                        <CommentComposer
                            targetId={target}
                            onPosted={() => void refreshLists(qc, (e) => e.includes(`/content/${target}/comments`))}
                        />
                    )
                ) : (
                    currentUser === false && (
                        <Link href="/login">
                            <Text className="text-sm text-accent-foreground">{t('Sign in to comment')}</Text>
                        </Link>
                    )
                ))}
            <Comments block={block} />
        </View>
    );
}

const COMMENTS_LIST = list<'social.comments'>(CommentItem, 'w-full', 'No comments yet.');

const NOTIFICATIONS_LIST = list<'notify.list'>(NotificationItem, 'w-full', 'No notifications.');

/** The viewer's notifications; seeing them marks them read, which clears the header's count. */
function NotificationsBlock({ block }: { block: TypedBlock<'notify.list'> }) {
    const Notifications = NOTIFICATIONS_LIST;
    const unread = (block.data?.items ?? []).some((n) => !n.read);
    useEffect(() => {
        if (unread) void rs().POST('/api/v1/notifications/read', { body: {} });
    }, [unread]);
    return <Notifications block={block} />;
}

/**
 * A feed with the post box above it: on the viewer's own feeds, on their own
 * profile's timeline, and on the timeline of a group they may post in.
 */
function feed<K extends 'timeline.home' | 'timeline.for_you' | 'timeline.profile'>(empty?: string) {
    const Feed = list<K>(ActivityCard as ComponentType<{ item: Paged<K>; index?: number }>, 'w-full', empty);
    return function FeedKind({ block }: { block: TypedBlock<K> }) {
        const { currentUser } = useCurrentUser();
        const profile = block.endpoint?.match(/\/profiles\/([^/?]+)\/timeline/)?.[1];
        const mine = !!currentUser && (profile === undefined || profile === String(currentUser.id));
        const groups = useMyGroups(!!currentUser && !mine && !!profile);
        const group = groups.find((g) => String(g.id) === profile && g.viewer?.can_post);
        return (
            <View className="gap-3">
                {mine && <FeedPostTrigger />}
                {group && <FeedPostTrigger contextId={String(group.id)} />}
                <Feed block={block} />
            </View>
        );
    };
}

/**
 * The member dashboard, drawn by NEO's `dashboard_stat` element as on UNA: the
 * profile with its switcher, a tile for each module's count, settings and
 * Sign out. una-rs's tiles carry UNA's keys, which the element filters by.
 */
const DashboardStat = lazyComponent(() => import('app/components/elements/dashboard-stat'), { name: 'DashboardStat' });

function DashboardBlock({ block }: { block: TypedBlock<'identity.dashboard'> }) {
    const messages = useCatalog();
    const modules = (block.data ?? []).map((tile) => ({
        key: tile.key,
        title: messages[tile.title_key] ?? tile.key,
        url: tile.path,
        count: tile.count,
        icon: lucide(tile.icon),
    }));
    return <DashboardStat data={{ modules }} />;
}

/** The words a search block was given: its endpoint's `q`. */
function searchWords(endpoint: string | null | undefined): string {
    const query = endpoint?.split('?')[1];
    return query ? (new URLSearchParams(query).get('q') ?? '') : '';
}

/** Where a search for `words` is: the search page with them in its URL. */
function searchPath(words: string): string {
    const q = words.trim();
    return q ? `/search?${new URLSearchParams({ q })}` : '/search';
}

const HITS_LIST = list<'search.content'>(HitCard, 'w-full', 'Nothing found.');

/** Found content, under a box to search again, as UNA's search page. */
function SearchContentBlock({ block }: { block: TypedBlock<'search.content'> }) {
    const { t } = useTranslation();
    const router = useRouter();
    const words = searchWords(block.endpoint);
    const [value, setValue] = useState(words);
    useEffect(() => setValue(words), [words]);
    const Hits = HITS_LIST;
    const go = () => router.push(searchPath(value));
    return (
        <View className="gap-3">
            <Row className="items-center gap-2">
                <Input
                    className="w-full flex-1 min-w-0"
                    rounded="full"
                    role="searchbox"
                    aria-label={t('Search')}
                    placeholder={t('Search') + '...'}
                    value={value}
                    onChangeText={setValue}
                    onSubmitEditing={go}
                />
                <NeoButton style="bordered" controlSize="small" label={t('Search')} onPress={go} />
            </Row>
            {words ? <Hits block={block} /> : <Text className="py-6 text-center text-sm text-muted-foreground">{t('Type what you’re looking for.')}</Text>}
        </View>
    );
}

/** People whose name or handle match; nothing when none do. */
function SearchProfilesBlock({ block }: { block: TypedBlock<'search.profiles'> }) {
    const { t } = useTranslation();
    const people = block.data ?? [];
    if (!people.length) return null;
    return (
        <View className="gap-2">
            {!!block.title && (
                <BlockTitle isBg={false} isPad={false} rounded={false}>
                    {t(block.title)}
                </BlockTitle>
            )}
            <View className="flex-row flex-wrap -mx-1">
                {people.map((profile) => (
                    <View key={profile.id} className="w-full sm:w-1/2 lg:w-1/3 p-1">
                        <ProfileCard item={profile} />
                    </View>
                ))}
            </View>
        </View>
    );
}

/** A block that shows one thing, on the block's surface. */
function view<K extends BlockKind>(View: ComponentType<{ data: NonNullable<BlockData[K]> }>) {
    return function ViewKind({ block }: { block: TypedBlock<K> }) {
        if (block.data == null) return null;
        return <View data={block.data as NonNullable<BlockData[K]>} />;
    };
}

/** A feed post's own page: the whole card, comments below it. */
function FeedPostView({ data }: { data: BlockData['timeline.feed_post'] }) {
    return <ActivityCard item={data} full />;
}

const LISTS: { [K in BlockKind]?: ComponentType<{ block: TypedBlock<K> }> } = {
    // NEO's own dashboard element draws its frame.
    'identity.dashboard': DashboardBlock,
    'posts.list': list<'posts.list'>(PostCard, 'bx_posts', 'No posts yet.'),
    'discussions.list': list<'discussions.list'>(DiscussionCard, 'bx_forum', 'No discussions yet.'),
    'groups.list': list<'groups.list'>(GroupCard, 'bx_groups', 'No groups yet.'),
    'identity.people': list<'identity.people'>(ProfileCard, 'bx_persons', 'No people yet.'),
    'timeline.home': feed<'timeline.home'>('Follow people or join groups to fill your feed.'),
    'timeline.public': list<'timeline.public'>(ActivityCard, 'w-full'),
    'timeline.hot': list<'timeline.hot'>(ActivityCard, 'w-full'),
    'timeline.for_you': feed<'timeline.for_you'>('Follow people or join groups to fill your feed.'),
    'timeline.profile': feed<'timeline.profile'>(),
    'social.comments': CommentsBlock,
    'notify.list': NotificationsBlock,
    'invites.mine': list<'invites.mine'>(InviteItem, 'w-full', 'You haven\'t invited anyone yet.'),
    'photos.list': list<'photos.list'>(FileItemCard, 'bx_photos', 'No photos yet.'),
    'videos.list': list<'videos.list'>(FileItemCard, 'bx_videos', 'No videos yet.'),
    'files.list': list<'files.list'>(FileItemCard, 'w-full', 'No files yet.'),
    'albums.list': list<'albums.list'>(AlbumCard, 'bx_posts', 'No albums yet.'),
    'albums.items': list<'albums.items'>(FileItemCard, 'bx_photos', 'This album is empty.'),
    'events.list': list<'events.list'>(EventCard, 'bx_events', 'No events yet.'),
    'events.attendees': list<'events.attendees'>(AttendeeItem, 'w-full', 'Nobody has answered yet.'),
    'search.content': SearchContentBlock,
    'search.profiles': SearchProfilesBlock,
};

const VIEWS: { [K in BlockKind]?: ComponentType<{ block: TypedBlock<K> }> } = {
    'posts.view': view<'posts.view'>(PostView),
    'events.view': view<'events.view'>(EventView),
    'discussions.view': view<'discussions.view'>(DiscussionView),
    'identity.profile': view<'identity.profile'>(ProfileView),
    'groups.view': view<'groups.view'>(GroupView),
    'discussions.categories': ({ block }) => (block.data == null ? null : <CategoriesView kind={block.kind} data={block.data} target={block.target} />),
    'posts.categories': ({ block }) => (block.data == null ? null : <CategoriesView kind={block.kind} data={block.data} target={block.target} />),
    'discussions.participants': view<'discussions.participants'>(ParticipantsView),
    'layout.text': view<'layout.text'>(TextView),
    'layout.menu': view<'layout.menu'>(MenuView),
    'layout.intro': view<'layout.intro'>(IntroView),
    'layout.form': FormBlock,
    'timeline.feed_post': view<'timeline.feed_post'>(FeedPostView),
    'photos.view': view<'photos.view'>(FileItemView),
    'videos.view': view<'videos.view'>(FileItemView),
    'files.view': view<'files.view'>(FileItemView),
    'albums.view': view<'albums.view'>(AlbumView),
    'agents.chat': view<'agents.chat'>(AgentChat),
    'identity.sessions': view<'identity.sessions'>(SessionsView),
    'notify.settings': view<'notify.settings'>(NotificationSettingsView),
    'fields.profile_info': view<'fields.profile_info'>(ProfileInfoView),
};

/** Views with nothing to show are left out, frame and title too: a profile none of whose fields the viewer may see. */
const EMPTY: { [K in BlockKind]?: (data: NonNullable<BlockData[K]>) => boolean } = {
    'fields.profile_info': (data) => !data.fields.length,
};

type ElementProps = { data: TypedBlock; uri?: string; blockWrapperProps?: Record<string, any>; extraProps?: { splash?: boolean } };

/**
 * The sign-in or sign-up form on the guest splash, on the landing and on the sign-in and sign-up
 * pages: the button across it. Its block draws the line to the other form and the terms under it (`lib/una-rs/page.ts`),
 * as UNA's sign-in and join blocks do.
 */
function SplashFormBlock({ block }: { block: TypedBlock<'layout.form'> }) {
    return <FormBlock block={block} signUp={false} compact />;
}

export default function UnaRsBlock({ data: block, uri, blockWrapperProps, extraProps }: ElementProps) {
    const preview = (block as PreviewBlock).preview;
    // NEO's sign-in and sign-up layouts draw the links around the form, as for UNA's.
    const formName = block.kind === 'layout.form' ? (block.data as { name?: string } | null)?.name : undefined;
    // The sign-in form beside a landing's intro (`/home`) is drawn as on its own page.
    const accountPage = formName === 'identity.login' || (uri === 'create-account' && formName === 'identity.register');
    const Item = ((extraProps?.splash && block.kind === 'layout.form') || accountPage
        ? SplashFormBlock
        : LISTS[block.kind] ?? VIEWS[block.kind]) as ComponentType<{ block: TypedBlock }> | undefined;
    let inner: React.ReactNode = null;
    const empty = EMPTY[block.kind] as ((data: unknown) => boolean) | undefined;
    if (!preview && empty && block.data != null && empty(block.data)) return null;
    if (block.error || !Item) {
        // In Studio's preview a block that can't show says so; on the site it's left out.
        if (!preview) return null;
        inner = <PreviewProblem block={block} />;
    } else if (block.kind in LISTS) {
        // Lists draw their own title and cards; views sit on the block's surface. The wrapper
        // without a frame still hides a list on the screens Studio says.
        inner = (
            <BlockWrapper {...blockWrapperProps} block={{ ...blockWrapperProps?.block, designbox_id: null }}>
                <Item block={block} />
            </BlockWrapper>
        );
    } else {
        inner = (
            <BlockWrapper {...blockWrapperProps}>
                <Item block={block} />
            </BlockWrapper>
        );
    }
    if (!preview) return inner;
    return (
        // `data-rs-block`, which the preview picks blocks by (web only).
        <View {...((isWeb ? { 'data-rs-block': block.id } : {}) as object)} className="relative">
            {inner}
            {preview.sample && (
                <View pointerEvents="none" className="absolute top-2 right-2 rounded-full bg-amber-400/90 px-2 py-0.5">
                    <Text className="text-[11px] font-semibold text-amber-950">{'Sample'}</Text>
                </View>
            )}
        </View>
    );
}

/** A block the preview can't draw: its type has no view here, or its data failed. */
function PreviewProblem({ block }: { block: TypedBlock }) {
    return (
        <View className="rounded-2xl border border-dashed border-border p-4">
            <Text className="text-sm font-medium text-foreground">{block.title || block.kind}</Text>
            <Text className="text-xs text-muted-foreground">
                {block.error ? `No data to show (${block.error.code ?? block.error.status}).` : 'This block type has no view in NEO yet.'}
            </Text>
        </View>
    );
}
