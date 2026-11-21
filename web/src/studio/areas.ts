/**
 * Studio's areas, in the order the rail lists them: the admin API's groups
 * (openapi.json, tag `admin` and the modules' admin routes). Each is a
 * placeholder until its screens are built (review.md, stage 2); `api` names
 * the routes it will stand on, so the skeleton doubles as a map.
 */
export type Area = { slug: string; api: string[] };

export const AREAS: Area[] = [
    { slug: 'dashboard', api: ['GET /admin/dashboard', 'GET /admin/studio/launcher'] },
    { slug: 'accounts', api: ['GET /admin/accounts', 'PUT /admin/accounts/{id}/roles/{role}'] },
    { slug: 'roles', api: ['GET /admin/roles', 'GET /admin/permissions', 'PUT /admin/roles/{role}/permissions/{permission}'] },
    { slug: 'settings', api: ['GET /admin/settings', 'PUT /admin/settings/{key}'] },
    { slug: 'languages', api: ['GET /admin/i18n/languages', 'PUT /admin/i18n/{locale}/{key}'] },
    { slug: 'pages', api: ['GET /admin/layout/pages', 'GET /admin/layout/menus', 'POST /admin/layout/preview'] },
    { slug: 'fields', api: ['GET /admin/fields', 'GET /admin/fields/lists'] },
    { slug: 'modules', api: ['GET /admin/modules', 'PUT /admin/modules/{name}'] },
    { slug: 'agents', api: ['GET /admin/agents', 'GET /admin/agents/providers'] },
    { slug: 'audit', api: ['GET /admin/audit'] },
];
