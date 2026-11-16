'use client';

import { createContext, useContext } from 'react';
import { api, type Schema } from './api';
import { useLoad } from './use-load';

type Group = Schema<'SettingsGroupInfo'>;
type ModuleState = Schema<'ModuleState'>;

type SettingsData = {
    groups?: Group[];
    modules?: ModuleState[];
    error: unknown;
    loading: boolean;
    /** Puts a group the server just returned in place of the old one. */
    replace: (group: Group) => void;
    reloadModules: () => Promise<void>;
};

const SettingsContext = createContext<SettingsData | null>(null);

/** Loads settings groups and modules once for every page under it. */
export function SettingsProvider({ children }: { children: React.ReactNode }) {
    const groups = useLoad(() => api.GET('/api/v1/admin/settings'));
    const modules = useLoad(() => api.GET('/api/v1/admin/modules'));
    const value: SettingsData = {
        groups: groups.data,
        modules: modules.data,
        error: groups.error ?? modules.error,
        loading: groups.loading || modules.loading,
        replace: (group) => groups.setData(groups.data?.map((g) => (g.key === group.key ? group : g))),
        reloadModules: modules.reload,
    };
    return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>;
}

export function useSettingsData(): SettingsData {
    const data = useContext(SettingsContext);
    if (!data) throw new Error('useSettingsData outside SettingsProvider');
    return data;
}

/** Whether a settings group belongs to a core module (and so to the Settings app). */
/** Settings groups the Designer edits; the Settings app leaves them out. */
export const DESIGNER_GROUPS = ['splash', 'branding', 'forms'];

export function isCoreGroup(group: Group, modules?: ModuleState[]): boolean {
    if (DESIGNER_GROUPS.includes(group.key)) return false;
    return modules?.find((m) => m.name === group.module)?.core ?? true;
}
