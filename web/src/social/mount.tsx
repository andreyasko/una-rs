/**
 * Where the blocks guests see (src/blocks/) hand over to a member's parts:
 * for a guest, and until a member's code has come, a block shows what the
 * server's template shows (the snapshot guardrail renders it so); for a
 * member, the lazy part named here takes its place. The parts are chunks of
 * their own, so a guest's page, and the takeover of a rendered one, carry
 * only this file.
 */
import { lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { me } from '../app/session';

/** A lazy part, asked for again if its chunk didn't come (app/chunks.ts, loaded here so the blocks' own tests don't run it). */
const later = <T,>(load: () => Promise<{ default: T }>) => () => import('../app/chunks').then((c) => c.patient(load)());

export const MemberActivity = lazy(later(() => import('./item').then((m) => ({ default: m.MemberActivity }))));
export const MemberItemBar = lazy(later(() => import('./item').then((m) => ({ default: m.MemberItemBar }))));
export const MemberFeed = lazy(later(() => import('./feed').then((m) => ({ default: m.MemberFeed }))));
export const Thread = lazy(later(() => import('./thread').then((m) => ({ default: m.Thread }))));

/** `member()` for someone signed in, once its code is here; `children`, what guests see, otherwise. */
export function ForMember(props: { member: () => JSX.Element; children?: JSX.Element }): JSX.Element {
    return (
        <Show when={me()} fallback={props.children}>
            <Loading fallback={props.children}>{props.member()}</Loading>
        </Show>
    );
}
