/**
 * What of Studio a viewer sees: an area, a tab or a button shows when the
 * viewer holds any one of what its route names in the API document
 * (`x-una-permission`, generated into permissions.gen.ts and checked
 * against openapi.json by scripts/studio-permissions.mjs). These are the
 * lists una-rs checks, so what shows is what would be allowed; una-rs
 * still checks every route.
 */
import type { Me } from '../app/api';
import { me } from '../app/session';
import type { Area } from './areas';
import { ROUTE_PERMISSIONS, type AdminRoute } from './permissions.gen';

/** Whether `me` holds one of `needs`; `studio` is any Studio permission. */
export function holds(me: Me | null | undefined, needs: readonly string[]): boolean {
    if (!me) return false;
    return needs.some((n) => (n === 'studio' ? me.permissions.some((p) => p.startsWith('studio.')) : me.permissions.includes(n)));
}

/** Whether `me` may call `route`, as its document names what opens it. */
export function may(me: Me | null | undefined, route: AdminRoute): boolean {
    return holds(me, ROUTE_PERMISSIONS[route]);
}

/** Whether `me` holds the Studio role `owner`. */
export const isOwner = (me: Me | null | undefined) => !!me?.studio_roles.includes('owner');

/** Whether the viewer may open an area: one of what any of its routes names. */
export const opens = (area: Area) => area.opens.some((route) => may(me(), route));
