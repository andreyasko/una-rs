/**
 * Studio's areas, in the order the rail lists them. Each names the route
 * that opens it (`opens`): it shows to viewers holding one of what that
 * route names (access.ts). `app` is the area's id in the launcher's
 * bookmarks, shared with the Next Studio's apps where it has the same one.
 * Built areas have a screen; the rest list the routes they will use.
 */
import type { AdminRoute } from './permissions.gen';

export type Area = {
    slug: string;
    /** The routes whose permissions open it: any one of them. */
    opens: AdminRoute[];
    /**
     * Member permissions that open it besides, for an area whose routes are a member role's rather than a part
     * of Studio's (moderation is `social.moderate`'s, which no Studio role holds).
     */
    holds?: string[];
    app: string;
    built: boolean;
    api?: string[];
};

export const AREAS: Area[] = [
    { slug: 'home', opens: ['getLauncher'], app: 'dashboard', built: true },
    { slug: 'moderation', opens: [], holds: ['social.moderate'], app: 'moderation', built: true },
    { slug: 'settings', opens: ['listSettings'], app: 'settings', built: true },
    { slug: 'permissions', opens: ['listPermissions'], app: 'permissions', built: true },
    { slug: 'roles', opens: ['listRoles', 'listStudioRoles'], app: 'roles', built: true },
    { slug: 'accounts', opens: ['listAccounts'], app: 'accounts', built: true },
    { slug: 'audit', opens: ['listAudit'], app: 'audit', built: true },
    { slug: 'jobs', opens: ['listJobs'], app: 'jobs', built: true },
    { slug: 'languages', opens: ['listAdminLanguages'], app: 'languages', built: true },
    { slug: 'pages', opens: ['listPages'], app: 'pages', built: true },
    { slug: 'fields', opens: ['listAdminFields'], app: 'forms', built: false, api: ['GET /admin/fields', 'GET /admin/fields/lists'] },
    { slug: 'modules', opens: ['listModules'], app: 'modules', built: true },
    { slug: 'agents', opens: ['listAgents'], app: 'agents', built: true },
];

export const areaPath = (slug: string) => (slug === 'home' ? '/studio' : `/studio/${slug}`);
