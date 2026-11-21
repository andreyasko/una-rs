/**
 * Whether the app shows Studio to this viewer, and loads its code. The one
 * place that decides it: the viewer holds one of what the routes opening
 * Studio's areas name (`STUDIO_OPENERS`, generated from openapi.json and
 * src/studio/areas.ts by scripts/studio-permissions.mjs). That is any Studio
 * permission (`studio.*`, the account's Studio roles', listed whether or not
 * two-factor is on, so Studio can tell an account without it to set it up),
 * and the member permissions some area's routes accept as well, such as
 * `admin.assign_roles` for Accounts (docs/access-model.md, A3). What each
 * part of Studio shows is decided in src/studio/access.ts, by the same
 * lists. It only hides: una-rs checks every Studio route itself.
 */
import type { Me } from './api';
import { STUDIO_OPENERS } from './studio-openers.gen';

/** Whether `me` holds one of `needs`; `studio` is any Studio permission. */
export function holds(me: Me | null | undefined, needs: readonly string[]): boolean {
    if (!me) return false;
    return needs.some((n) => (n === 'studio' ? me.permissions.some((p) => p.startsWith('studio.')) : me.permissions.includes(n)));
}

export function canOpenStudio(me: Me | null | undefined): boolean {
    return holds(me, STUDIO_OPENERS);
}
