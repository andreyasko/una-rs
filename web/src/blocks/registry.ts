/**
 * Which component shows a block of each kind: the kinds una-rs renders for
 * guests (`RENDERERS` in crates/una-web/src/public/render.rs), each with the
 * component of the template it uses there. `cargo test -p una-web` fails
 * when this map and the server's differ, and scripts/test-blocks.mjs when a
 * component and its template render different trees. Part of the lazy
 * Resolved chunk, never the first load.
 */
import type { JSX } from '@solidjs/web';
import type { BlockProps } from './parts';
import { Activity } from './activity';
import { Album } from './album';
import { AlbumList } from './album_list';
import { Attendees } from './attendees';
import { Categories } from './categories';
import { Comments } from './comments';
import { Discussion } from './discussion';
import { DiscussionList } from './discussion_list';
import { Event } from './event';
import { EventList } from './event_list';
import { Feed } from './feed';
import { Form } from './form';
import { Group } from './group';
import { Intro } from './intro';
import { Media } from './media';
import { MediaList } from './media_list';
import { People } from './people';
import { Post } from './post';
import { PostList } from './post_list';
import { Profile } from './profile';
import { ProfileInfo } from './profile_info';
import { Profiles } from './profiles';
import { Splash } from './splash';
import { Text } from './text';

/** The splash `GET /layout/resolve` sends beside the page, shown as a block of this kind. */
export const SPLASH = 'layout.splash';

export const BLOCKS: Record<string, (props: BlockProps) => JSX.Element> = {
    'layout.text': Text,
    'layout.intro': Intro,
    'layout.form': Form,
    'layout.splash': Splash,
    'posts.view': Post,
    'posts.list': PostList,
    'discussions.view': Discussion,
    'discussions.list': DiscussionList,
    'discussions.categories': Categories,
    'discussions.participants': People,
    'posts.categories': Categories,
    'identity.profile': Profile,
    'identity.people': Profiles,
    'groups.view': Group,
    'groups.list': Profiles,
    'albums.view': Album,
    'albums.list': AlbumList,
    'events.view': Event,
    'events.list': EventList,
    'events.attendees': Attendees,
    'timeline.public': Feed,
    'timeline.hot': Feed,
    'timeline.for_you': Feed,
    'timeline.profile': Feed,
    'timeline.feed_post': Activity,
    'photos.view': Media,
    'videos.view': Media,
    'files.view': Media,
    'photos.list': MediaList,
    'videos.list': MediaList,
    // An album's photos and videos: the same items as those lists, in the album's order.
    'albums.items': MediaList,
    'files.list': MediaList,
    'social.comments': Comments,
    'fields.profile_info': ProfileInfo,
};
