'use client';

import { useCallback, useEffect, useState } from 'react';

type Loaded<T> = { data?: T; error?: unknown };

/** Runs `load` on mount and on `reload()`; keeps the last data while reloading. */
export function useLoad<T>(load: () => Promise<Loaded<T>>, deps: unknown[] = []) {
    const [data, setData] = useState<T | undefined>(undefined);
    const [error, setError] = useState<unknown>(undefined);
    const [loading, setLoading] = useState(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
    const run = useCallback(load, deps);
    const reload = useCallback(async () => {
        setLoading(true);
        const result = await run();
        setData(result.data);
        setError(result.error);
        setLoading(false);
    }, [run]);
    useEffect(() => {
        void reload();
    }, [reload]);
    return { data, error, loading, reload, setData };
}
