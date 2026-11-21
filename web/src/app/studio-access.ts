/**
 * Whether the app shows Studio to this viewer, and loads its code. The one
 * place that decides it, so the Studio permissions /me will list (slice A3,
 * docs/access-model.md) replace the fallback here and nowhere else. It only
 * hides: una-rs checks every Studio route itself.
 *
 * - When /me has a `studio` field (the Studio permissions the session
 *   holds), any one of them opens Studio.
 * - Until then, a `studio.*` permission in `permissions` does.
 * - Until those exist, the admin role does: `admin.manage`, which una-rs's
 *   admin API asks for and only admin holds by default, read from
 *   `permissions` rather than by the role's name (A2: permissions, not
 *   role names), with the role itself as the last resort.
 */
import type { Me } from './api';

export function canOpenStudio(me: Me | null | undefined): boolean {
    if (!me) return false;
    const field = (me as Me & { studio?: unknown }).studio;
    if (Array.isArray(field)) return field.length > 0;
    if (me.permissions.some((p) => p.startsWith('studio.'))) return true;
    return me.permissions.includes('admin.manage') || me.roles.includes('admin');
}
