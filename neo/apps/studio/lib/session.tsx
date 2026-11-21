'use client';

import { createContext, useCallback, useContext, useEffect, useState } from 'react';
import { api, type Me } from './api';

type Session = {
    /** `undefined` while loading, `null` when signed out. */
    me: Me | null | undefined;
    reload: () => Promise<void>;
    signOut: () => Promise<void>;
};

const SessionContext = createContext<Session>({
    me: undefined,
    reload: async () => {},
    signOut: async () => {},
});

export function SessionProvider({ children }: { children: React.ReactNode }) {
    const [me, setMe] = useState<Me | null | undefined>(undefined);
    const reload = useCallback(async () => {
        const { data } = await api.GET('/api/v1/me');
        setMe(data ?? null);
    }, []);
    const signOut = useCallback(async () => {
        await api.POST('/api/v1/auth/logout');
        setMe(null);
    }, []);
    useEffect(() => {
        void reload();
    }, [reload]);
    return <SessionContext.Provider value={{ me, reload, signOut }}>{children}</SessionContext.Provider>;
}

export function useSession() {
    return useContext(SessionContext);
}

/**
 * Studio's parts, as the server names them (`x-una-permission` on each admin
 * route): UNA's seven categories, `studio.roles` and `studio.apps`. The
 * account's Studio roles hold them, never a member role, and they don't
 * change with the acting profile.
 */
export const STUDIO = {
    appearance: 'studio.appearance',
    structure: 'studio.structure',
    content: 'studio.content',
    users: 'studio.users',
    configuration: 'studio.configuration',
    extensions: 'studio.extensions',
    integrations: 'studio.integrations',
    roles: 'studio.roles',
    apps: 'studio.apps',
} as const;
/** Any part of Studio. */
export const ANY_STUDIO = 'studio';
export const MODERATE = 'social.moderate';
/** Gives member roles other than the staff ones, without Studio's users part. */
export const ASSIGN_ROLES = 'admin.assign_roles';

/** Whether the viewer holds `permission`, or any one of a list of them. */
export function can(me: Me | null | undefined, permission: string | readonly string[]): boolean {
    if (!me) return false;
    if (typeof permission !== 'string') return permission.some((p) => can(me, p));
    if (permission === ANY_STUDIO) return me.permissions.some((p) => p.startsWith('studio.'));
    return me.permissions.includes(permission);
}
