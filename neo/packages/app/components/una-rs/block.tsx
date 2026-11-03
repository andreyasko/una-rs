/**
 * The `una_rs_block` element: one block of a una-rs page, drawn by the
 * component for its kind. Data is typed per kind by the generated client.
 */
import type { ComponentType } from 'react';
import { BlockWrapper as JsBlockWrapper } from 'app/components/block-wrapper';
import { layoutForList } from 'app/customization/functions';
import type { BlockData, BlockKind, Page, TypedBlock } from 'app/lib/una-rs/client';
import { ActivityCard, CommentItem, DiscussionCard, GroupCard, NotificationItem, PostCard } from './cards';
import { RsListBlock } from './list-block';
import {
    CategoriesView,
    DiscussionView,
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
        return (
            <RsListBlock
                endpoint={block.endpoint}
                first={block.data as Page<{ id: string }> | null | undefined}
                title={block.title}
                layout={preset === 'w-full' ? 'w-full' : layoutForList(preset)}
                Card={Card as ComponentType<{ item: { id: string }; index?: number }>}
                empty={empty}
            />
        );
    };
}

/** A block that shows one thing, on the block's surface. */
function view<K extends BlockKind>(View: ComponentType<{ data: NonNullable<BlockData[K]> }>) {
    return function ViewKind({ block }: { block: TypedBlock<K> }) {
        if (block.data == null) return null;
        return <View data={block.data as NonNullable<BlockData[K]>} />;
    };
}

const LISTS: { [K in BlockKind]?: ComponentType<{ block: TypedBlock<K> }> } = {
    'posts.list': list<'posts.list'>(PostCard, 'bx_posts', 'No posts yet.'),
    'discussions.list': list<'discussions.list'>(DiscussionCard, 'bx_forum', 'No discussions yet.'),
    'groups.list': list<'groups.list'>(GroupCard, 'bx_groups', 'No groups yet.'),
    'timeline.home': list<'timeline.home'>(ActivityCard, 'w-full', 'Follow people or join groups to fill your feed.'),
    'timeline.public': list<'timeline.public'>(ActivityCard, 'w-full'),
    'timeline.hot': list<'timeline.hot'>(ActivityCard, 'w-full'),
    'timeline.for_you': list<'timeline.for_you'>(ActivityCard, 'w-full', 'Follow people or join groups to fill your feed.'),
    'timeline.profile': list<'timeline.profile'>(ActivityCard, 'w-full'),
    'social.comments': list<'social.comments'>(CommentItem, 'w-full', 'No comments yet.'),
    'notify.list': list<'notify.list'>(NotificationItem, 'w-full', 'No notifications.'),
};

const VIEWS: { [K in BlockKind]?: ComponentType<{ block: TypedBlock<K> }> } = {
    'posts.view': view<'posts.view'>(PostView),
    'discussions.view': view<'discussions.view'>(DiscussionView),
    'identity.profile': view<'identity.profile'>(ProfileView),
    'groups.view': view<'groups.view'>(GroupView),
    'discussions.categories': view<'discussions.categories'>(CategoriesView),
    'discussions.participants': view<'discussions.participants'>(ParticipantsView),
    'layout.text': view<'layout.text'>(TextView),
    'layout.menu': view<'layout.menu'>(MenuView),
};

type ElementProps = { data: TypedBlock; blockWrapperProps?: Record<string, any> };

export default function UnaRsBlock({ data: block, blockWrapperProps }: ElementProps) {
    if (block.error) return null;
    const Item = (LISTS[block.kind] ?? VIEWS[block.kind]) as ComponentType<{ block: TypedBlock }> | undefined;
    if (!Item) return null;
    // Lists draw their own title and cards; views sit on the block's surface.
    if (block.kind in LISTS) return <Item block={block} />;
    return (
        <BlockWrapper {...blockWrapperProps}>
            <Item block={block} />
        </BlockWrapper>
    );
}
