/**
 * A feed block for a member, until stage 4a's feeds take its place: the page
 * of activities the layout came with, each as a member's card, with the
 * composer on top where a post written here would show (the home feeds, and
 * the viewer's own timeline). A post written goes on top at once; a deleted
 * item leaves (bus.ts).
 */
import { createSignal, For, lazy, Loading, Show, onCleanup } from 'solid-js';
import type { JSX } from '@solidjs/web';
import type { Schemas } from '../app/api';
import { patient } from '../app/chunks';
import { activeProfile } from '../app/session';
import type { Block } from '../blocks/parts';
import type { Activity } from './api';
import { onItems } from './bus';
import { MemberActivity } from './item';

const Composer = lazy(patient(() => import('../compose/composer').then((m) => ({ default: m.Composer }))));

/** The profile a `timeline.profile` block shows, from its endpoint. */
const owner = (block: Block) => /\/profiles\/([^/]+)\/timeline/.exec(block.endpoint ?? '')?.[1] ?? null;

export function MemberFeed(props: { block: Block }): JSX.Element {
    const d = () => props.block.data as Schemas['Page_Activity'];
    const [added, setAdded] = createSignal<Activity[]>([]);
    const [gone, setGone] = createSignal<string[]>([]);
    const writes = () => (props.block.kind === 'timeline.profile' ? owner(props.block) === activeProfile()?.id : props.block.kind !== 'timeline.hot');
    onCleanup(
        onItems((e) => {
            if (e.type === 'deleted') setGone((list) => [...list, e.item]);
            else if (e.type === 'posted' && writes() && !e.activity.object.context_id) setAdded((list) => [e.activity, ...list]);
        }),
    );
    const items = () => [...added(), ...d().items].filter((a) => !gone().includes(a.object.id));
    return (
        <>
            <Show when={writes()}>
                <Loading>
                    <Composer />
                </Loading>
            </Show>
            <ol class="feed" data-ui="member-feed">
                <For each={items()} keyed={(a) => a.id}>
                    {(a) => (
                        <li>
                            <MemberActivity a={a()} />
                        </li>
                    )}
                </For>
            </ol>
        </>
    );
}
