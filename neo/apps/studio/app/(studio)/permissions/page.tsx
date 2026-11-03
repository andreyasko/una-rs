'use client';

import { PermissionGrid } from '@/components/permission-grid';
import { PageHeader } from '@/components/ui';

export default function PermissionsPage() {
    return (
        <>
            <PageHeader title="Permissions" description="Each module declares its permissions and which roles get them. Override a role here; Default goes back to the module’s choice." />
            <PermissionGrid />
        </>
    );
}
