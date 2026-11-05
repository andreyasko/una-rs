'use client';

import { useEffect, useState } from 'react';
import { api, type Schema } from './api';

type Branding = Schema<'Branding'>;

/** The site's branding, and a setter for what a save returned. */
export function useBranding() {
    const [branding, setBranding] = useState<Branding | null>(null);
    const [error, setError] = useState<unknown>(null);
    useEffect(() => {
        let live = true;
        void api.GET('/api/v1/branding').then((result) => {
            if (!live) return;
            if (!result.response.ok || !result.data) setError({ status: result.response.status });
            else setBranding(result.data);
        });
        return () => {
            live = false;
        };
    }, []);
    return { branding, setBranding, error };
}
