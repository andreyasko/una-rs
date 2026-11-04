'use client';

import { useState } from 'react';
import { PermissionGrid } from '@/components/permission-grid';
import { RolesEditor } from '@/components/roles-editor';
import { PageHeader } from '@/components/ui';

const SECTIONS = [
    { id: 'roles', title: 'Roles', description: 'Roles are what UNA calls membership levels. Give them titles, storage limits, and turn them on or off.' },
    { id: 'grid', title: 'Permissions', description: 'Each module declares its permissions and which roles get them. Override a role here; Default goes back to the module’s choice.' },
] as const;

export default function PermissionsPage() {
    const [section, setSection] = useState<(typeof SECTIONS)[number]['id']>('roles');
    const current = SECTIONS.find((s) => s.id === section)!;
    return (
        <>
            <PageHeader title="Permissions" description={current.description} />
            <div role="tablist" aria-label="Sections" className="mb-4 flex gap-1 border-b border-line">
                {SECTIONS.map((s) => (
                    <button
                        key={s.id}
                        role="tab"
                        type="button"
                        aria-selected={section === s.id}
                        onClick={() => setSection(s.id)}
                        className={`-mb-px border-b-2 px-3 py-2 text-sm ${section === s.id ? 'border-accent font-medium text-ink' : 'border-transparent text-muted hover:text-ink'}`}
                    >
                        {s.title}
                    </button>
                ))}
            </div>
            <div role="tabpanel">{section === 'roles' ? <RolesEditor /> : <PermissionGrid />}</div>
        </>
    );
}
