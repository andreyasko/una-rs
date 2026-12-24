import type { JSX } from '@solidjs/web';
import { Byline } from '../../blocks/parts';
import { Audience, Face, Who } from '../../member/parts';
import type { Shown } from '../../member/model';
import { PROFILES } from '../fixtures';
import { Specimen, type SpecimenMeta } from '../specimen';

const DEMO_SHOWN: Shown = {
    id: '9101',
    kind: 'post',
    title: 'Sample post',
    text: '',
    body_html: null,
    author: PROFILES[0],
    anonymous: false,
    audience: 'friends',
    at: '2026-11-28T04:10:00Z',
    media: [],
    links: [],
    poll: null,
    counts: { reactions: 12, comments: 4, reposts: 1, views: 88, score: 24 },
    may: null,
    mine: { reaction: null, vote: null, favorited: false },
    actions: [],
    marks: [],
    event: null,
    whole: false,
};

function AvatarsDemo(): JSX.Element {
    return (
        <>
            <Specimen
                id="avatars-faces"
                title="Avatars, initials and the unified 8-step scale"
                description="Real member/parts.tsx Face component (44/40px default) alongside the unified --avatar-* tokens (20/28/36/44/64/96/160/320 standard; 16/24/32/40/56/80/128/256 compact)."
                source="member/parts.tsx + app.css"
                tags={['avatar', 'face', 'initials', 'scale']}
            >
                <div class="ui-avatar-row">
                    <div class="ui-avatar-demo">
                        <span class="avatar size-2xs" aria-hidden="true">M</span>
                        <span>2xs (20/16)</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-xs" aria-hidden="true">M</span>
                        <span>xs (28/24)</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-sm" aria-hidden="true">M</span>
                        <span>sm (36/32)</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <Face p={PROFILES[0]} />
                        <span>md · Face (44/40)</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-lg" aria-hidden="true">M</span>
                        <span>lg (64/56)</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="avatar size-xl" aria-hidden="true">M</span>
                        <span>xl (96/80)</span>
                    </div>
                    <div class="ui-avatar-demo">
                        <span class="ui-face-sq" aria-hidden="true">OG</span>
                        <span>Org / Group</span>
                    </div>
                </div>
            </Specimen>

            <Specimen
                id="avatars-bylines"
                title="Bylines, who lines and audience chips"
                description="Live blocks/parts.tsx Byline and member/parts.tsx Who + Audience pills across person, organization, and anonymous authors."
                source="blocks/parts.tsx + member/parts.tsx"
                tags={['byline', 'who', 'audience', 'anonymous']}
            >
                <div class="ui-compare">
                    <div class="ui-compare-col">
                        <div class="ui-compare-col-head">
                            <h3>Member who line</h3>
                            <span class="chip">member/parts.tsx</span>
                        </div>
                        <Who shown={DEMO_SHOWN} />
                        <Who shown={{ ...DEMO_SHOWN, author: PROFILES[2], audience: 'members' }} />
                        <Who shown={{ ...DEMO_SHOWN, author: null, anonymous: true, audience: 'public' }} />
                    </div>
                    <div class="ui-compare-col">
                        <div class="ui-compare-col-head">
                            <h3>Block byline and audience chips</h3>
                            <span class="chip">blocks/parts.tsx</span>
                        </div>
                        <Byline p={PROFILES[0]} at="2026-11-26T09:30:00Z" />
                        <Byline p={PROFILES[1]} at="2026-11-24T17:15:00Z" />
                        <div class="ui-specimen-row">
                            <span class="chip">public (hidden by default)</span>
                            <Audience audience="members" />
                            <Audience audience="friends" />
                            <Audience audience="selected" />
                            <Audience audience="private" />
                        </div>
                    </div>
                </div>
            </Specimen>
        </>
    );
}

export const AVATAR_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'avatars-faces',
        section: 'avatars',
        title: 'Avatars, bylines and audience chips',
        description: 'Face initials, size scale, entity shapes, member Who lines, block Bylines, and audience pills.',
        source: 'member/parts.tsx + blocks/parts.tsx',
        tags: ['avatar', 'face', 'byline', 'who', 'audience', 'profile'],
        render: () => <AvatarsDemo />,
    },
];
