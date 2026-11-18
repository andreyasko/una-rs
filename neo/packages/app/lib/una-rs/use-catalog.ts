import { useCallback } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { TTL_MS, catalog, catalogWithPlurals, plainCatalog, translate, type Messages } from './i18n';

const NONE: Messages = {};

/**
 * una-rs's catalog for the app's language, for reading messages straight
 * out of: `messages[key]` is the text to show, with una-rs's `{{` already a
 * brace. Empty until it arrives. A message that takes arguments is filled
 * in with `useTranslate`, not from this one.
 */
export function useCatalog(): Messages {
    const { i18n } = useTranslation();
    const locale = i18n.language || 'en';
    const { data } = useQuery(['una-rs', 'i18n', locale], () => catalog(locale), { staleTime: TTL_MS });
    return data ? plainCatalog(data) : NONE;
}

/**
 * Fills in a message of una-rs's catalog for the app's language:
 * `t('notify.email.digest.subject', { count: 3, site })`. A plural takes
 * the form its number has in the language the message is written in, which
 * is English for one the app's language borrows. `''` until the catalog
 * arrives and for a key it doesn't have, so `t(key, args) || fallback`
 * reads well.
 *
 * Categories come from the runtime's `Intl.PluralRules`. Hermes has none
 * today, so on iOS and Android a plural takes its `=N` branch or `other`
 * until the app carries a polyfill: don't show a message with a plural
 * there before it does.
 */
export function useTranslate(): (key: string, args?: Record<string, string | number>) => string {
    const { i18n } = useTranslation();
    const locale = i18n.language || 'en';
    const { data } = useQuery(['una-rs', 'i18n', locale, 'plurals'], () => catalogWithPlurals(locale), { staleTime: TTL_MS });
    return useCallback((key, args) => (data ? translate(data, key, args) : ''), [data]);
}
