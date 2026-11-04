'use client';

import { KeyRound, UserRoundKey } from 'lucide-static';
import { useState } from 'react';
import { AppFrame } from '@/components/app-frame';
import { PermissionGrid } from '@/components/permission-grid';
import { RolesEditor } from '@/components/roles-editor';
import { PageHeader } from '@/components/ui';

const SECTIONS = [
    { id: 'roles', title: 'Roles', icon: UserRoundKey, description: 'Roles are what UNA calls membership levels. Give them titles and storage limits, and turn them on or off.' },
    { id: 'grid', title: 'Permissions', icon: KeyRound, description: 'Each module declares its permissions and which roles get them. Override a role here; Default goes back to the module’s choice.' },
];

export default function PermissionsPage() {
    const [section, setSection] = useState('roles');
    const current = SECTIONS.find((s) => s.id === section)!;
    return (
        <AppFrame label="Permissions sections" sections={SECTIONS} current={section} onSelect={setSection}>
            <PageHeader title={current.title} description={current.description} />
            {section === 'roles' ? <RolesEditor /> : <PermissionGrid />}
        </AppFrame>
    );
}
