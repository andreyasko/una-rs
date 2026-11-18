import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { TTL_MS, catalog, plainCatalog, type Messages } from './i18n';

const NONE: Messages = {};

/**
 * una-rs's catalog for the app's language, for reading messages straight
 * out of: `messages[key]` is the text to show, with una-rs's `{{` already a
 * brace. Empty until it arrives. A message that takes arguments is filled
 * in with `format` from the catalog as una-rs sent it (`catalog()`), not
 * from this one.
 */
export function useCatalog(): Messages {
    const { i18n } = useTranslation();
    const locale = i18n.language || 'en';
    const { data } = useQuery(['una-rs', 'i18n', locale], () => catalog(locale), { staleTime: TTL_MS });
    return data ? plainCatalog(data) : NONE;
}
