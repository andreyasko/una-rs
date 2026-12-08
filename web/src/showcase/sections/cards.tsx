import type { JSX } from '@solidjs/web';
import { BLOCKS } from '../../blocks/registry';
import { ScoreView } from '../../social/actions';
import { InlineSwitch } from '../../ui/switch';
import { ACTIVITY_FEED, DISCUSSIONS, GROUPS, POSTS, PROFILES } from '../fixtures';
import { Specimen, type SpecimenMeta } from '../specimen';

const PencilIcon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z" />
    </svg>
);

const TrashIcon = () => (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M10 11v6M14 11v6M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" />
    </svg>
);

function CardsDemo(): JSX.Element {
    const PostListBlock = BLOCKS['posts.list']!;
    const DiscussionListBlock = BLOCKS['discussions.list']!;
    const ActivityBlock = BLOCKS['timeline.feed_post']!;
    const ProfilesBlock = BLOCKS['identity.people']!;
    const GroupsBlock = BLOCKS['groups.list']!;

    return (
        <>
            <Specimen
                id="cards-posts"
                title="Archetype 1: Browse Content Cards & Featured Discussions"
                description="Shadow-only u-card elevation, 16:9 wells, Lucide metadata icons, Option A Featured Discussion cards and flat bx_score capsule."
                source="blocks/post_list.tsx + blocks/discussion_list.tsx"
                tags={['archetype-1', 'cards', 'posts', 'discussions', 'bx_score']}
            >
                <PostListBlock
                    block={{
                        kind: 'posts.list',
                        title: 'Recent posts',
                        full: true,
                        data: { items: POSTS, next_cursor: null },
                    }}
                />
                <DiscussionListBlock
                    block={{
                        kind: 'discussions.list',
                        title: 'Featured discussions',
                        design: { view: 'row' },
                        data: { items: DISCUSSIONS, next_cursor: null },
                    }}
                />
            </Specimen>

            <Specimen
                id="cards-discussions-rows"
                title="Archetype 3: Grouped Compact Discussion Rows & Feed Activity"
                description="Grouped 20px discussion rows (68px min height, reply mark, bx_score capsule, Created/Commented segmented switcher) alongside Feed Activity card."
                source="blocks/discussion_list.tsx + member/parts.tsx"
                tags={['archetype-3', 'discussions', 'feed', 'poll']}
            >
                <DiscussionListBlock
                    block={{
                        kind: 'discussions.list',
                        title: 'Discussions',
                        data: { items: DISCUSSIONS, next_cursor: null },
                    }}
                />
                <div class="social-bar">
                    <ScoreView score={42} vote={1} />
                    <ScoreView score={-2} vote={-1} size="compact" />
                </div>
                <ActivityBlock
                    block={{
                        kind: 'timeline.feed_post',
                        title: '',
                        data: ACTIVITY_FEED,
                    }}
                />
            </Specimen>

            <Specimen
                id="cards-people-groups"
                title="Archetype 2 & 4: Profile/Context Cards & 44px Sidebar Rows"
                description="4-col / row-strip Profile & Group cards paired with compact 44px -8px-pulled sidebar horizontal rows."
                source="blocks/profiles.tsx"
                tags={['archetype-2', 'archetype-4', 'people', 'groups', 'sidebar']}
            >
                <ProfilesBlock
                    block={{
                        kind: 'identity.people',
                        title: 'People and organizations',
                        design: { view: 'row' },
                        data: { items: PROFILES, next_cursor: null },
                    }}
                />
                <div class="ui-compare">
                    <div class="ui-compare-col">
                        <ProfilesBlock
                            block={{
                                kind: 'identity.people',
                                title: 'Sidebar compact people',
                                compact: true,
                                data: { items: PROFILES.slice(0, 3), next_cursor: null },
                            }}
                        />
                    </div>
                    <div class="ui-compare-col">
                        <GroupsBlock
                            block={{
                                kind: 'groups.list',
                                title: 'Sidebar compact groups',
                                compact: true,
                                data: { items: GROUPS.slice(0, 3), next_cursor: null },
                            }}
                        />
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="cards-manage"
                title="Archetype 5: Manage / Grid Table Rows"
                description="Rounded 12px hairline grid with 36px category badges, semantic soft-tinted pills, ui-switch, max 2 icon actions."
                source="ui/ui.css + studio/manage.tsx"
                tags={['archetype-5', 'manage', 'grid', 'studio']}
            >
                <div class="manage-wrap">
                    <div class="table-scroll">
                        <table class="table manage-table">
                            <thead>
                                <tr>
                                    <th scope="col">Item</th>
                                    <th scope="col">Status</th>
                                    <th scope="col">Enabled</th>
                                    <th scope="col" class="end">Actions</th>
                                </tr>
                            </thead>
                            <tbody>
                                <tr>
                                    <th scope="row" class="manage-primary-cell">
                                        <div class="manage-cell-main">
                                            <span class="manage-thumb u-media-well" aria-hidden="true">M</span>
                                            <div class="manage-copy">
                                                <div class="manage-title">Member</div>
                                                <div class="manage-sub">Standard account role</div>
                                            </div>
                                        </div>
                                    </th>
                                    <td data-label="Status"><span class="u-pill ok">Active</span></td>
                                    <td data-label="Enabled"><InlineSwitch label="Toggle Member" checked={true} onChange={() => {}} /></td>
                                    <td class="end manage-actions-cell">
                                        <span class="manage-actions">
                                            <button type="button" class="button ghost icon small" aria-label="Edit Member" title="Edit Member">
                                                <PencilIcon />
                                            </button>
                                            <button type="button" class="button ghost icon small manage-danger-btn" aria-label="Delete Member" title="Delete Member">
                                                <TrashIcon />
                                            </button>
                                        </span>
                                    </td>
                                </tr>
                            </tbody>
                        </table>
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="cards-states"
                title="Empty, loading and error card states"
                description="Standard feedback containers used across feeds, lists and detail pages."
                source="app.css"
                tags={['empty', 'loading', 'error']}
            >
                <div class="ui-compare">
                    <div class="ui-empty-box">
                        <strong>No matching items</strong>
                        <p class="ui-specimen-desc">Try clearing a filter or searching with fewer words.</p>
                    </div>
                    <div class="ui-compare-col" aria-busy="true">
                        <div class="ui-compare-col-head">
                            <h3>Loading placeholder</h3>
                            <span class="chip">aria-busy</span>
                        </div>
                        <p class="ui-compare-note">Content is arriving from the server or local sync store…</p>
                    </div>
                </div>
            </Specimen>
        </>
    );
}

export const CARD_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'cards-posts',
        section: 'cards',
        title: 'All five Card Consolidation archetypes',
        description: 'Browse Content/Discussions, Profile/Context grids, Feed/Discussion rows, Sidebar rows, and Studio Manage tables.',
        source: 'blocks/* + studio/manage.tsx',
        tags: ['card', 'post', 'discussion', 'feed', 'profile', 'group', 'manage', 'bx_score'],
        render: () => <CardsDemo />,
    },
];
