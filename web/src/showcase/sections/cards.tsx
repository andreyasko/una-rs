import type { JSX } from '@solidjs/web';
import { BLOCKS } from '../../blocks/registry';
import { ACTIVITY_FEED, GROUPS, POSTS, PROFILES } from '../fixtures';
import { Specimen, type SpecimenMeta } from '../specimen';

function CardsDemo(): JSX.Element {
    const PostListBlock = BLOCKS['posts.list']!;
    const ActivityBlock = BLOCKS['timeline.feed_post']!;
    const ProfilesBlock = BLOCKS['identity.people']!;
    const GroupsBlock = BLOCKS['groups.list']!;

    return (
        <>
            <Specimen
                id="cards-posts"
                title="Post cards (blocks/post_list.tsx)"
                description="Real PostList block component driven by typed Page_Post fixtures, sharing the exact DOM tree as server-rendered guest pages."
                source="blocks/post_list.tsx"
                tags={['cards', 'posts', 'SSR twin']}
            >
                <PostListBlock
                    block={{
                        kind: 'posts.list',
                        title: 'Recent posts',
                        data: { items: POSTS, next_cursor: null },
                    }}
                />
            </Specimen>

            <Specimen
                id="cards-feed"
                title="Feed activity card with poll (blocks/parts.tsx)"
                description="Real Activity block showing author byline, sanitized rich HTML body, poll results, and counts."
                source="blocks/activity.tsx"
                tags={['activity', 'feed', 'poll']}
            >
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
                title="People and groups lists (blocks/profiles.tsx)"
                description="Real Profiles block rendering people, organizations, and groups with handles and profile routing."
                source="blocks/profiles.tsx"
                tags={['people', 'groups', 'list']}
            >
                <div class="ui-compare">
                    <div class="ui-compare-col">
                        <ProfilesBlock
                            block={{
                                kind: 'identity.people',
                                title: 'People and organizations',
                                data: { items: PROFILES.slice(0, 3), next_cursor: null },
                            }}
                        />
                    </div>
                    <div class="ui-compare-col">
                        <GroupsBlock
                            block={{
                                kind: 'groups.list',
                                title: 'Community groups',
                                data: { items: GROUPS, next_cursor: null },
                            }}
                        />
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
        title: 'Cards, feeds, people and groups',
        description: 'Real PostList cards, ActivityCard with poll, People/Groups lists, and Empty/Loading states.',
        source: 'blocks/*',
        tags: ['card', 'post', 'feed', 'activity', 'poll', 'group', 'people', 'empty'],
        render: () => <CardsDemo />,
    },
];
