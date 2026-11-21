'use client';

import { FolderTree, Inbox, KeyRound, LayoutGrid, Settings2 } from 'lucide-static';
import { useParams } from 'next/navigation';
import { useState } from 'react';
import { AppFrame } from '@/components/app-frame';
import { CategoriesEditor, type CategoryModule } from '@/components/categories-editor';
import { InviteRequests } from '@/components/invite-requests';
import { LoadError } from '@/components/load-error';
import { PermissionGrid } from '@/components/permission-grid';
import { SettingsEditor } from '@/components/settings-editor';
import { Card, Loading, Notice, PageHeader, Switch, TextLink } from '@/components/ui';
import { moduleLook, type ModuleExtra } from '@/lib/apps';
import { api, describe } from '@/lib/api';
import { useConfirmed } from '@/lib/confirm';
import { STUDIO, can, useSession } from '@/lib/session';
import { useLoad } from '@/lib/use-load';

type Section = 'settings' | 'permissions' | 'blocks' | ModuleExtra;

const SECTION_ICONS: Record<Section, string> = {
    settings: Settings2,
    permissions: KeyRound,
    blocks: LayoutGrid,
    categories: FolderTree,
    requests: Inbox,
};

const SECTION_TITLES: Record<Section, string> = {
    settings: 'Settings',
    permissions: 'Permissions',
    blocks: 'Blocks',
    categories: 'Categories',
    requests: 'Requests',
};

/**
 * What an extra tab's routes check. A module app opens to its part of Studio
 * or configuration, and configuration opens neither: categories are content's
 * or the module's `manage_categories`, and invitation requests extensions' (the
 * Invitations app's part) or the member staff permission `invites.manage`.
 */
function extraNeeds(extra: ModuleExtra, module: string): string[] {
    switch (extra) {
        case 'categories':
            return [STUDIO.content, `${module}.manage_categories`];
        case 'requests':
            return [STUDIO.extensions, 'invites.manage'];
    }
}

/** A module's own app: its settings, permissions, block types and extras. */
export default function ModuleApp() {
    const params = useParams<{ name: string; tab?: string[] }>();
    const name = decodeURIComponent(params.name);
    const confirmed = useConfirmed();
    const look = moduleLook(name);
    const { me } = useSession();
    // Member permissions are configuration's, block types structure's, and
    // switching a module on or off is `studio.apps`: an app opened by
    // another part of Studio (content, extensions) shows what that part
    // opens.
    const configures = can(me, STUDIO.configuration);
    const structures = can(me, STUDIO.structure);
    const switches = can(me, STUDIO.apps);

    const modules = useLoad(() => api.GET('/api/v1/admin/modules'));
    const groups = useLoad(() => api.GET('/api/v1/admin/settings'));
    const permissions = useLoad(() => (configures ? api.GET('/api/v1/admin/permissions') : Promise.resolve({ data: [] })), [configures]);
    const blocks = useLoad(() => (structures ? api.GET('/api/v1/admin/layout/blocks') : Promise.resolve({ data: [] })), [structures]);
    const [toggleError, setToggleError] = useState<unknown>(null);
    const [toggling, setToggling] = useState(false);

    const error = modules.error ?? groups.error ?? permissions.error ?? blocks.error;
    if (error) return <LoadError error={error} />;
    if (!modules.data || !groups.data || !permissions.data || !blocks.data) return <Loading />;

    const module = modules.data.find((m) => m.name === name);
    if (!module) return <Notice tone="error">There’s no module called {name}.</Notice>;

    const own = {
        groups: groups.data.filter((g) => g.module === name),
        permissions: permissions.data.filter((p) => p.module === name),
        blocks: blocks.data.filter((b) => b.module === name),
    };
    const sections: Section[] = [
        ...(own.groups.length ? (['settings'] as const) : []),
        ...(own.permissions.length ? (['permissions'] as const) : []),
        ...(own.blocks.length ? (['blocks'] as const) : []),
        ...(look.extras ?? []).filter((extra) => can(me, extraNeeds(extra, name))),
    ];
    const requested = params.tab?.[0] as Section | undefined;
    const section = requested && sections.includes(requested) ? requested : sections[0];

    const toggle = async (enabled: boolean) => {
        setToggling(true);
        setToggleError(null);
        const result = await confirmed(() => api.PUT('/api/v1/admin/modules/{name}', { params: { path: { name } }, body: { enabled } }));
        setToggling(false);
        if (result.error) setToggleError(result.error);
        await modules.reload();
    };

    const dependents = modules.data.filter((m) => m.depends_on.includes(name) && m.enabled).map((m) => m.name);

    return (
        <AppFrame
            label={`${look.title} sections`}
            current={section}
            sections={sections.map((s) => ({ id: s, title: SECTION_TITLES[s], icon: SECTION_ICONS[s], href: `/apps/${encodeURIComponent(name)}/${s}` }))}
        >
            <PageHeader
                title={look.title}
                description={look.description}
                actions={
                    module.core ? (
                        <span className="rounded bg-bg px-2 py-1 text-xs text-muted">Core module, always on</span>
                    ) : (
                        <label className="flex items-center gap-3 text-sm">
                            <span>{module.enabled ? 'On' : 'Off'}</span>
                            <Switch label={`${look.title} enabled`} checked={module.enabled} disabled={toggling || !switches} onChange={(on) => void toggle(on)} />
                        </label>
                    )
                }
            />
            <div className="mb-6 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted">
                <span className="font-mono">{module.name} {module.version}</span>
                {module.depends_on.length > 0 && <span>Needs {module.depends_on.join(', ')}</span>}
                {dependents.length > 0 && <span>Needed by {dependents.join(', ')}</span>}
            </div>
            {toggleError ? <div className="mb-4"><Notice tone="error">{describe(toggleError)}</Notice></div> : null}
            {!module.enabled && (
                <div className="mb-4">
                    <Notice>This module is off: its routes, blocks and forms are hidden from the site. Its settings and data stay.</Notice>
                </div>
            )}

            {!section && <p className="text-sm text-muted">This module has nothing to configure.</p>}
            {section === 'settings' && (
                <div className="space-y-6">
                    {own.groups.map((group) => (
                        <SettingsEditor key={group.key} group={group} onSaved={(g) => groups.setData(groups.data?.map((x) => (x.key === g.key ? g : x)))} />
                    ))}
                </div>
            )}
            {section === 'permissions' && <PermissionGrid module={name} />}
            {section === 'blocks' && (
                <div className="space-y-3">
                    <p className="text-sm text-muted">
                        Block types this module offers to pages. Place them in <TextLink href="/pages">Pages</TextLink>.
                    </p>
                    <ul className="space-y-2">
                        {own.blocks.map((block) => (
                            <li key={block.kind}>
                                <Card className="p-3">
                                    <div className="flex flex-wrap items-baseline justify-between gap-2">
                                        <span className="font-mono text-sm">{block.kind}</span>
                                        <span className="text-xs text-muted">{block.paged ? 'Paged list' : 'Single'}{block.endpoint ? ` · GET /api/v1${block.endpoint}` : ''}</span>
                                    </div>
                                    <p className="mt-1 text-sm text-muted">{block.description}</p>
                                </Card>
                            </li>
                        ))}
                    </ul>
                </div>
            )}
            {section === 'categories' && (name === 'posts' || name === 'discussions') && <CategoriesEditor module={name as CategoryModule} />}
            {section === 'requests' && name === 'invites' && <InviteRequests />}
        </AppFrame>
    );
}
