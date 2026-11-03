import { useQuery } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { TTL_MS, catalog, type Messages } from './i18n';

/** una-rs's catalog for the app's language. Empty until it arrives. */
export function useCatalog(): Messages {
    const { i18n } = useTranslation();
    const locale = i18n.language || 'en';
    const { data } = useQuery(['una-rs', 'i18n', locale], () => catalog(locale), { staleTime: TTL_MS });
    return data ?? {};
}
