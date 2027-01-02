/**
 * Studio's apps and canonical single-word categories. Each app names the
 * admin route(s) whose permissions open it (`opens`), or a member permission
 * (`holds`, Moderation's), its launcher id (`app`, shared with the server's
 * `studio_apps` and `studio_bookmarks` tables), its recommended default
 * category in the App Library, and its icon.
 */
import type { AdminRoute } from './permissions.gen';

export type CategoryKey =
    | 'appearance'
    | 'structure'
    | 'content'
    | 'actors'
    | 'system'
    | 'agents'
    | 'extensions';

export const CATEGORIES: readonly CategoryKey[] = [
    'appearance',
    'structure',
    'content',
    'actors',
    'system',
    'agents',
    'extensions',
];

export type StudioIconName =
    | 'home'
    | 'languages'
    | 'pages'
    | 'fields'
    | 'moderation'
    | 'categories'
    | 'accounts'
    | 'roles'
    | 'permissions'
    | 'payments'
    | 'settings'
    | 'jobs'
    | 'audit'
    | 'agents'
    | 'modules';

export type NoticeKey = 'moderation' | 'failed_jobs' | 'invite_requests';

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
    /** Default recommended category in the App Library (undefined only for the Launcher root `home`). */
    category?: CategoryKey;
    icon: StudioIconName;
    /** Operational notice counter associated with this app, if any. */
    notice?: NoticeKey;
    built: boolean;
    api?: string[];
};

export const AREAS: Area[] = [
    { slug: 'home', opens: ['getLauncher'], app: 'dashboard', icon: 'home', built: true },
    { slug: 'languages', opens: ['listAdminLanguages'], app: 'languages', category: 'appearance', icon: 'languages', built: true },
    { slug: 'pages', opens: ['listPages'], app: 'pages', category: 'structure', icon: 'pages', built: true },
    { slug: 'fields', opens: ['listAdminFields'], app: 'forms', category: 'structure', icon: 'fields', built: true },
    { slug: 'moderation', opens: [], holds: ['social.moderate'], app: 'moderation', category: 'content', icon: 'moderation', notice: 'moderation', built: true },
    { slug: 'categories', opens: ['listAdminDiscussionCategories', 'listAdminPostCategories'], app: 'categories', category: 'content', icon: 'categories', built: true },
    { slug: 'accounts', opens: ['listAccounts'], app: 'accounts', category: 'actors', icon: 'accounts', built: true },
    { slug: 'roles', opens: ['listRoles', 'listStudioRoles'], app: 'roles', category: 'actors', icon: 'roles', built: true },
    { slug: 'permissions', opens: ['listPermissions'], app: 'permissions', category: 'actors', icon: 'permissions', built: true },
    { slug: 'payments', opens: ['listPaymentOrders'], app: 'payments', category: 'actors', icon: 'payments', built: true },
    { slug: 'settings', opens: ['listSettings'], app: 'settings', category: 'system', icon: 'settings', built: true },
    { slug: 'jobs', opens: ['listJobs'], app: 'jobs', category: 'system', icon: 'jobs', notice: 'failed_jobs', built: true },
    { slug: 'audit', opens: ['listAudit'], app: 'audit', category: 'system', icon: 'audit', built: true },
    { slug: 'agents', opens: ['listAgents'], app: 'agents', category: 'agents', icon: 'agents', built: true },
    { slug: 'modules', opens: ['listModules'], app: 'modules', category: 'extensions', icon: 'modules', built: true },
];

export const areaPath = (slug: string) => (slug === 'home' ? '/studio' : `/studio/${slug}`);
export const areaBySlug = (slug: string) => AREAS.find((a) => a.slug === slug);
export const areaByApp = (app: string) => AREAS.find((a) => a.app === app);
