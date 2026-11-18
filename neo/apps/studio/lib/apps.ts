import type { IconName } from './icons';
import { ADMIN, MODERATE } from './session';

/** Launcher sections, in order. */
export const GROUPS = [
    { id: 'configuration', title: 'Configuration' },
    { id: 'structure', title: 'Structure' },
    { id: 'oversight', title: 'Oversight' },
    { id: 'apps', title: 'Apps' },
] as const;

export type GroupId = (typeof GROUPS)[number]['id'];

export type App = {
    id: string;
    title: string;
    /** One line for search and the launcher's tooltip. */
    description: string;
    href: string;
    icon: IconName;
    group: GroupId;
    /** Permission the viewer needs to see it; `null` for everyone signed in. */
    needs: string | null;
};

/** Studio's own apps. Module apps come from the server's module list. */
export const SYSTEM_APPS: App[] = [
    { id: 'dashboard', title: 'Dashboard', description: 'The site at a glance: people, content, storage and queues.', href: '/dashboard', icon: 'dashboard', group: 'oversight', needs: ADMIN },
    { id: 'designer', title: 'Designer', description: 'Logos, icon, default cover, the guests’ splash and the installed app.', href: '/designer', icon: 'designer', group: 'configuration', needs: ADMIN },
    { id: 'settings', title: 'Settings', description: 'Site-wide settings of the core modules.', href: '/settings', icon: 'settings', group: 'configuration', needs: ADMIN },
    { id: 'languages', title: 'Languages', description: 'The languages the site is offered in, and its wording in each.', href: '/languages', icon: 'module', group: 'configuration', needs: ADMIN },
    { id: 'modules', title: 'Modules', description: 'Turn optional modules on and off.', href: '/modules', icon: 'modules', group: 'configuration', needs: ADMIN },
    { id: 'permissions', title: 'Permissions', description: 'What each role may do, and quotas.', href: '/permissions', icon: 'permissions', group: 'configuration', needs: ADMIN },
    { id: 'security', title: 'Security', description: 'Two-factor authentication for your account.', href: '/security', icon: 'security', group: 'configuration', needs: null },
    { id: 'agents', title: 'Agents', description: 'AI agents: chats, events, schedules and webhooks, with the tools they use.', href: '/agents', icon: 'agents', group: 'configuration', needs: ADMIN },
    { id: 'pages', title: 'Pages', description: 'Server-driven pages and their blocks.', href: '/pages', icon: 'pages', group: 'structure', needs: ADMIN },
    { id: 'forms', title: 'Forms', description: 'Profile fields of people and organizations, and the lists they choose from.', href: '/forms', icon: 'forms', group: 'structure', needs: ADMIN },
    { id: 'menus', title: 'Menus', description: 'Site navigation.', href: '/menus', icon: 'menus', group: 'structure', needs: ADMIN },
    { id: 'moderation', title: 'Moderation', description: 'Reports and items waiting for approval.', href: '/moderation', icon: 'moderation', group: 'oversight', needs: MODERATE },
    { id: 'accounts', title: 'Accounts', description: 'Find accounts and give them roles.', href: '/accounts', icon: 'accounts', group: 'oversight', needs: ADMIN },
    { id: 'audit', title: 'Audit log', description: 'Every administrative change.', href: '/audit', icon: 'audit', group: 'oversight', needs: ADMIN },
];

export type ModuleExtra = 'categories' | 'requests';

type ModuleLook = { title: string; description: string; icon: IconName; extras?: ModuleExtra[] };

/**
 * How Studio shows modules it knows. Any other optional module still gets an
 * app, named after it, with the generic icon and the generic sections.
 */
const MODULES: Record<string, ModuleLook> = {
    posts: { title: 'Posts', description: 'Articles with covers, categories and scheduling.', icon: 'posts', extras: ['categories'] },
    discussions: { title: 'Discussions', description: 'Forum threads in categories.', icon: 'discussions', extras: ['categories'] },
    groups: { title: 'Groups', description: 'Communities with members and roles.', icon: 'groups' },
    timeline: { title: 'Timeline', description: 'Feeds, reposts and the hot list.', icon: 'timeline' },
    search: { title: 'Search', description: 'Full-text search of content and profiles.', icon: 'search' },
    invites: { title: 'Invitations', description: 'Invite-only joining and requests for an invitation.', icon: 'module', extras: ['requests'] },
    photos: { title: 'Photos', description: 'Pictures, one for each upload.', icon: 'module' },
    videos: { title: 'Videos', description: 'Uploaded videos, transcoded to play anywhere, and video links.', icon: 'module' },
    files: { title: 'Files', description: 'Documents and other files to download.', icon: 'module' },
    albums: { title: 'Albums', description: 'Ordered collections of photos and videos.', icon: 'module' },
};

/** Titles for settings groups that live in the Settings app, in display order. */
export const SETTINGS_TITLES: Record<string, string> = {
    site: 'Site',
    identity: 'Accounts',
    admin: 'Administration',
    roles: 'Roles',
    social: 'Social',
    spam: 'Spam check',
    link_previews: 'Link previews',
    media: 'Media',
    kernel: 'System',
};

/** Known groups in `SETTINGS_TITLES` order, then the rest by key. */
export function bySettingsOrder(a: { key: string }, b: { key: string }): number {
    const order = Object.keys(SETTINGS_TITLES);
    const rank = (key: string) => (order.includes(key) ? order.indexOf(key) : order.length);
    return rank(a.key) - rank(b.key) || a.key.localeCompare(b.key);
}

export function humanize(name: string): string {
    const text = name.replace(/[_.-]+/g, ' ');
    return text.charAt(0).toUpperCase() + text.slice(1);
}

export function moduleLook(name: string): ModuleLook {
    return MODULES[name] ?? { title: humanize(name), description: `The ${name} module.`, icon: 'module' };
}

export function moduleApp(name: string): App {
    const look = moduleLook(name);
    return { id: `module:${name}`, title: look.title, description: look.description, href: `/apps/${name}`, icon: look.icon, group: 'apps', needs: ADMIN };
}

/** Optional modules get their own app; core modules' settings live in Settings. */
export function hasOwnApp(module: { core: boolean; name: string }): boolean {
    return !module.core && !SYSTEM_MODULES.includes(module.name);
}

/** Optional modules with a Studio app of their own (they're switched on and off in Modules). */
const SYSTEM_MODULES = ['agents'];

/** The app a Studio path belongs to, for the header. */
export function appForPath(pathname: string): App | null {
    const module = pathname.match(/^\/apps\/([^/]+)/)?.[1];
    if (module) return moduleApp(decodeURIComponent(module));
    return SYSTEM_APPS.find((app) => pathname === app.href || pathname.startsWith(`${app.href}/`)) ?? null;
}

/** Apps in the dock of every admin until the site picks its own. */
export const DEFAULT_FEATURED = ['dashboard', 'settings'];
