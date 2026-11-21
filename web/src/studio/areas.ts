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
    app: string;
    built: boolean;
    api?: string[];
};

export const AREAS: Area[] = [
    { slug: 'home', opens: ['getLauncher'], app: 'dashboard', built: true },
    { slug: 'settings', opens: ['listSettings'], app: 'settings', built: true },
    { slug: 'permissions', opens: ['listPermissions'], app: 'permissions', built: true },
    { slug: 'roles', opens: ['listRoles', 'listStudioRoles'], app: 'roles', built: true },
    { slug: 'accounts', opens: ['listAccounts'], app: 'accounts', built: true },
    { slug: 'audit', opens: ['listAudit'], app: 'audit', built: true },
    { slug: 'languages', opens: ['listAdminLanguages'], app: 'languages', built: false, api: ['GET /admin/i18n/languages', 'PUT /admin/i18n/{locale}/{key}'] },
    { slug: 'pages', opens: ['listPages'], app: 'pages', built: false, api: ['GET /admin/layout/pages', 'GET /admin/layout/menus', 'POST /admin/layout/preview'] },
    { slug: 'fields', opens: ['listAdminFields'], app: 'forms', built: false, api: ['GET /admin/fields', 'GET /admin/fields/lists'] },
    { slug: 'modules', opens: ['listModules'], app: 'modules', built: false, api: ['GET /admin/modules', 'PUT /admin/modules/{name}'] },
    { slug: 'agents', opens: ['listAgents'], app: 'agents', built: false, api: ['GET /admin/agents', 'GET /admin/agents/providers'] },
];

export const areaPath = (slug: string) => (slug === 'home' ? '/studio' : `/studio/${slug}`);
