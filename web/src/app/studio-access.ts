/**
 * Whether the app shows Studio to this viewer, and loads its code. The one
 * place that decides it: any Studio permission (`studio.*`) in `/me`'s
 * `permissions` opens Studio (docs/access-model.md, A3). They are the
 * account's Studio roles' and listed whether or not two-factor is on, so
 * Studio can tell an account without it to set it up. What each part of
 * Studio shows is decided in src/studio/access.ts, by what its routes name
 * in the API document. It only hides: una-rs checks every Studio route
 * itself.
 */
import type { Me } from './api';

export function canOpenStudio(me: Me | null | undefined): boolean {
    return !!me && me.permissions.some((p) => p.startsWith('studio.'));
}
