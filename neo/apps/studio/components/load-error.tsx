'use client';

import { describe, problemOf } from '@/lib/api';
import { Notice, TextLink } from './ui';

/** Why a Studio page couldn't load, with the way out where there is one. */
export function LoadError({ error }: { error: unknown }) {
    const code = problemOf(error)?.code;
    if (code === 'two_factor_required') {
        return (
            <Notice tone="error">
                Administration needs two-factor authentication on this account. <TextLink href="/security">Turn it on</TextLink>, then come back.
            </Notice>
        );
    }
    if (code === 'permission_denied') {
        return <Notice tone="error">This account can’t do that.</Notice>;
    }
    return <Notice tone="error">{describe(error)}</Notice>;
}
