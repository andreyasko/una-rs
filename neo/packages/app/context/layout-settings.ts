'use client';
import { create } from 'zustand';
import { useCallback, useEffect } from 'react';
import { persistedGet, persistedSet } from 'app/lib/util/storage';
import { appSetting } from 'app/lib/util'
import { NEO_BACKEND } from 'app/config'
import { Appearance, Platform } from 'react-native'
import * as RNLocalize from "react-native-localize";
import { fetcher } from 'app/lib/fetcher'
import { rs } from 'app/lib/una-rs/client'
import { mayHaveSession } from 'app/lib/una-rs/session'
import { changeI18nLanguage } from 'app/lib/i18n-resources'
import emitter, { EVENTS } from 'app/context/emitter';
import { clearAllPageCache } from 'app/lib/cache/clear-page-cache';
import type { SoundLevel } from 'app/lib/sound/config';

const STORAGE_KEY = 'layout-settings';
const LANG_MODE_COOKIE = 'neo_lang';
const LANG_CODE_COOKIE = 'neo_lang_code';
// Settings use the historical misspelling; keep this key aligned with settings/layout.js.
const AVAILABLE_LANGS_SETTING_KEY = 'avaliable_langs';

/** User layout preferences, persisted locally (defaults from `layout.defaults` setting). */
export type LayoutSettings = {
    /** `light` / `dark` / `auto`. */
    theme?: 'light' | 'dark' | 'auto' | string;
    /** Layout variant name. */
    name?: string;
    density?: string;
    /** Language code or `auto` (device language). */
    lang?: string;
    /** The user's level of interface sounds; unset follows UNA's settings. `false` (older builds) is `off`. */
    sounds?: SoundLevel | boolean;
    [key: string]: unknown;
};

const DEFAULT_LAYOUT_SETTINGS: LayoutSettings = appSetting('layout', 'defaults')

const normalizeLangCode = (value: unknown) => String(value || '')
    .toLowerCase()
    .split(/[-_]/)[0];

const getDefaultLangCode = (): string => {
    const langs = appSetting('layout', AVAILABLE_LANGS_SETTING_KEY);
    const supportedLangs = Array.isArray(langs)
        ? langs.filter((lang: string) => lang && lang !== 'auto')
        : [];
    const fallback = supportedLangs[0] || 'en';

    try {
        const localeCodes: string[] = Platform.OS === 'web'
            ? (typeof navigator !== 'undefined'
                ? [
                    typeof Intl !== 'undefined' ? Intl.DateTimeFormat().resolvedOptions().locale : '',
                    ...(navigator.languages || []),
                    navigator.language,
                ].filter(Boolean)
                : [])
            : RNLocalize.getLocales().map((locale) => locale.languageTag || locale.languageCode);

        const matchedLang = localeCodes
            .map(normalizeLangCode)
            .find((langCode) => supportedLangs.includes(langCode));

        return matchedLang || fallback;
    } catch (e) {
        console.warn('Failed to get locales:', e);
        return fallback;
    }
};

/**
 * Device language for `auto`, read once: every `useLayoutSettings` consumer
 * resolves it on each render, and the locale lookup (Intl / RNLocalize) is not
 * free. Not cached during SSR, where there is no device.
 */
let deviceLangCode: string | null = null;
const getDeviceLangCode = (): string => {
    if (Platform.OS === 'web' && typeof window === 'undefined') return getDefaultLangCode();
    if (deviceLangCode === null) deviceLangCode = getDefaultLangCode();
    return deviceLangCode;
};

const resolveLangCode = (value: string | undefined): string => value && value != 'auto' ? value : getDeviceLangCode();

const getCookieValue = (name: string): string => {
    if (Platform.OS !== 'web' || typeof document === 'undefined') return '';
    return document.cookie
        .split('; ')
        .find((row) => row.startsWith(name + '='))
        ?.split('=')
        .slice(1)
        .join('=') || '';
};

const decodeCookieValue = (value = '') => {
    try {
        return decodeURIComponent(value);
    } catch {
        return '';
    }
};

const setCookieValue = (name: string, value: string | undefined) => {
    if (Platform.OS !== 'web' || typeof document === 'undefined') return;
    document.cookie = `${name}=${encodeURIComponent(value || '')}; path=/; max-age=31536000; SameSite=Lax`;
};

const syncLanguageCookies = (mode: string | undefined, langCode: string) => {
    setCookieValue(LANG_MODE_COOKIE, mode || 'auto');
    setCookieValue(LANG_CODE_COOKIE, langCode);
};

/** How long the page waits for una-rs to take the member's language before it goes on switching. */
const ACCOUNT_LANG_TIMEOUT_MS = 3000;

/**
 * Saves the language on the member's una-rs account. The switch that
 * follows (a reload on web) waits on this, but only for a moment: a request
 * that never settles would leave the page in the new language's words with
 * the old language's pages. The request isn't called off when the wait
 * ends, and is marked to outlive the page, so a slow answer still saves the
 * choice. Whatever una-rs answers, or doesn't, the language is already
 * chosen on this device.
 */
const saveAccountLang = async (langCode: string) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const waitedEnough = new Promise<void>((resolve) => {
        timer = setTimeout(resolve, ACCOUNT_LANG_TIMEOUT_MS);
    });
    const saved = rs()
        .PATCH('/api/v1/me', { body: { locale: langCode }, keepalive: true })
        .then(
            () => undefined,
            (e: unknown) => console.warn('Failed to update remote language:', e),
        );
    try {
        await Promise.race([saved, waitedEnough]);
    } finally {
        clearTimeout(timer);
    }
};

/**
 * Tells the server the language just chosen. On una-rs it goes on the
 * member's account, which words their emails and pushes; a guest has no
 * account, and the cookies carry their choice. A language the site doesn't
 * serve is refused there (`locale_not_served`) and nothing is made of it:
 * the app stays in the member's choice on this device.
 */
const syncRemoteLang = async (langCode: string) => {
    if (NEO_BACKEND === 'una-rs') {
        if (await mayHaveSession()) await saveAccountLang(langCode);
        return;
    }
    await fetcher(
        '/api.php?r=system/get_page_by_request/TemplServicePages&params[]=home&lang=' +
        encodeURIComponent(langCode)
    );
};

const syncAutoLangCookies = (langCode: string) => {
    if (Platform.OS !== 'web') return;
    const currentCookieLang = decodeCookieValue(getCookieValue(LANG_CODE_COOKIE));
    if (currentCookieLang === langCode) return;

    syncLanguageCookies('auto', langCode);
};

const LANG_RELOAD_KEY = 'neo-lang-reload';

/**
 * Web: the server rendered the page in the language of the cookies (or
 * Accept-Language). When the stored preference differs, switching the shared
 * i18n instance now makes the page blocks, which hydrate later inside
 * Suspense, render in another language than their server HTML (React #418).
 * Reload instead, once per language and session: the cookies are synced by
 * then, so the server renders the right language. With cookies blocked the
 * second time falls back to switching in place.
 */
const reloadForLang = (mode: string | undefined, langCode: string): boolean => {
    if (Platform.OS !== 'web' || typeof document === 'undefined') return false;
    const serverLang = document.documentElement.lang;
    if (!serverLang || serverLang === langCode) return false;
    try {
        if (window.sessionStorage.getItem(LANG_RELOAD_KEY) === langCode) return false;
        window.sessionStorage.setItem(LANG_RELOAD_KEY, langCode);
    } catch {
        return false;
    }
    syncLanguageCookies(mode, langCode);
    window.location.reload();
    return true;
};

type LayoutSettingsStore = {
    layoutSettings: LayoutSettings;
    hydrated: boolean;
    setLayoutSettings: (value: LayoutSettings) => Promise<void>;
    updateLayoutSettings: (partial: Partial<LayoutSettings>) => Promise<void>;
    /** Load persisted settings, apply the language, sync language cookies (web). */
    hydrate: () => Promise<void>;
};

export const useLayoutSettingsStore = create<LayoutSettingsStore>()((set, get) => ({
    layoutSettings: DEFAULT_LAYOUT_SETTINGS,
    hydrated: false,

    setLayoutSettings: async (value) => {
        await persistedSet(STORAGE_KEY, value);
        set({ layoutSettings: value });
    },

    updateLayoutSettings: async (partial) => {
        const current = get().layoutSettings || {};
        const updated = { ...current, ...partial };
        await persistedSet(STORAGE_KEY, updated);
        set({ layoutSettings: updated });
    },

    hydrate: async () => {
        try {
            const stored = await persistedGet(STORAGE_KEY);
            const parsed: LayoutSettings = stored && typeof stored === 'object' ? stored : DEFAULT_LAYOUT_SETTINGS;
            const resolvedLangCode = resolveLangCode(parsed?.lang);
            // Stay unhydrated: Providers would otherwise switch the language too.
            if (reloadForLang(parsed?.lang, resolvedLangCode)) return;
            await changeI18nLanguage(resolvedLangCode);
            set({ layoutSettings: parsed, hydrated: true });
            if (parsed?.lang === 'auto') {
                syncAutoLangCookies(resolvedLangCode);
            } else {
                syncLanguageCookies(parsed?.lang, resolvedLangCode);
            }
        } catch (e) {
            console.error('Hydratation error layoutSettings:', e);
            const fallbackLangCode = resolveLangCode(DEFAULT_LAYOUT_SETTINGS?.lang);
            await changeI18nLanguage(fallbackLangCode);
            syncLanguageCookies(DEFAULT_LAYOUT_SETTINGS?.lang, fallbackLangCode);
            set({ layoutSettings: DEFAULT_LAYOUT_SETTINGS, hydrated: true });
        }
    },
}));

export const useLayoutSettings = () => {
    const isWeb = Platform.OS == 'web'
    const layoutSettings = useLayoutSettingsStore((state) => state.layoutSettings);
    const hydrated = useLayoutSettingsStore((state) => state.hydrated);
    const setLayoutSettings = useCallback(
        async (value: any) => {
            await useLayoutSettingsStore.getState().setLayoutSettings(value);
        },
        []
    );

    const updateLayoutSettings = useCallback(
        async (partial: Partial<LayoutSettings>) => {
            await useLayoutSettingsStore.getState().updateLayoutSettings(partial);
        },
        []
    );

    const setThemeName = useCallback(
        async (value: any) => {
            if (!isWeb) {
                const nativeValue = value == 'auto' ? null : value;
                Appearance.setColorScheme(nativeValue);
            }
            await useLayoutSettingsStore.getState().updateLayoutSettings({ theme: value });
        }, [isWeb]
    );

    const setLayoutName = useCallback(
        async (value: any) => {
            await useLayoutSettingsStore.getState().updateLayoutSettings({ name: value });
        }, []
    );

    const setSoundLevel = useCallback(
        async (value: SoundLevel) => {
            await useLayoutSettingsStore.getState().updateLayoutSettings({ sounds: value });
        }, []
    );

    const setDensity = useCallback(
        async (value: any) => {
            await useLayoutSettingsStore.getState().updateLayoutSettings({ density: value });
        }, []
    );

    const setLang = useCallback(
        async (value: any) => {
            const v2 = resolveLangCode(value);
            await changeI18nLanguage(v2)
            await useLayoutSettingsStore.getState().updateLayoutSettings({ lang: value });
            syncLanguageCookies(value, v2);

            try {
                await syncRemoteLang(v2)
            } catch (e) {
                console.warn('Failed to update remote language:', e);
            }

            if (isWeb && typeof window !== 'undefined') {
                window.location.reload();
            } else {
                clearAllPageCache();
                emitter.emit(EVENTS.page, { action: 'reload' });
            }
        }, [isWeb]
    );

    useEffect(() => {
        if (!hydrated) {
            useLayoutSettingsStore.getState().hydrate();
        }
    }, [hydrated]);

    const { density, name: layoutName, theme: themeName, lang } = layoutSettings ?? {};
    const langCode = resolveLangCode(lang);
    // The language `auto` picks, whatever is chosen now (the footer's System option names it).
    const autoLangCode = getDeviceLangCode();
    const storedSounds = layoutSettings?.sounds;
    const ownSoundLevel: SoundLevel | undefined = storedSounds === false ? 'off' : typeof storedSounds === 'string' ? storedSounds : undefined;

    return { layoutSettings, setLayoutSettings, updateLayoutSettings, hydrated, density, layoutName, themeName, setThemeName, setLayoutName, setDensity, setLang, lang, langCode, autoLangCode, ownSoundLevel, setSoundLevel };
};
