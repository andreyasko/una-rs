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

export const ADMIN = 'admin.manage';
export const MODERATE = 'social.moderate';

export function can(me: Me | null | undefined, permission: string): boolean {
    return !!me?.permissions.includes(permission);
}
