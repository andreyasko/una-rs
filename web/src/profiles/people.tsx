/**
 * People, for a signed-in member (docs/web-member-profiles.md, "People"):
 * the layout's `identity.people` block, the site's profiles newest first
 * (or its featured ones), read as every other list is (lists/controls.tsx),
 * its words and tabs the page's header's. `GET /people` may answer a page
 * with fewer rows, or none, and still a cursor, so there is more until the
 * cursor is gone.
 *
 * Each row has the actions una-rs says it offers (`profile_row`); one
 * dismissed leaves the list.
 *
 * A lazy chunk, loaded where the page has the block.
 */
import { createMemo, createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Frame, type BlockProps } from '../blocks/parts';
import { useMore } from '../lists/controls';
import { ListEmpty } from '../lists/empty';
import type { ProfileRow } from './api';
import { PeopleList } from './people-list';
import './profiles.css';

const view = (p: ProfileRow) => ({ profile: p, actions: p.actions });

export function People(props: BlockProps): JSX.Element {
    const { items, busy, More, next } = useMore<ProfileRow>(props);
    const [gone, setGone] = createSignal<ReadonlySet<string>>(new Set());
    const rows = createMemo(() => items().filter((p) => !gone().has(p.id)));
    return (
        <Frame block={props.block} renderer="profiles" surface="canvas" count={rows().length || (next() ? 1 : 0)} empty={<ListEmpty {...props} />}>
            <Show when={rows().length}>
                <PeopleList rows={rows()} view={view} shelf={props.block.design?.view === 'row'} compact={props.block.compact} busy={busy()} onGone={(p) => setGone((was) => new Set(was).add(p.id))} />
            </Show>
            <More />
        </Frame>
    );
}
