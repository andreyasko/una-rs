/**
 * Display settings in a popover: light, dark or the system's, the density,
 * Increase contrast and Reduce motion (frame/access.tsx), and the
 * language. A member's language is their account's (`PATCH /me`); a guest's
 * is kept in this browser. Loaded on intent, with UI SDK's popover.
 */
import { For, lazy, Loading, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Popover } from '../ui/popover';
import { send } from '../app/send';
import { applyLocale, catalog, languages, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { loadMe, me } from '../app/session';
import { setTheme, theme, type Theme } from '../app/theme';

// Its own chunk, loaded from here and from Settings, so the first load names neither.
const AccessChoices = lazy(() => import('./access').then((m) => ({ default: m.AccessChoices })));

const THEMES: Theme[] = ['system', 'light', 'dark'];

/** `languageFirst`: opened from the footer's language (frame/footer.tsx), the language leads, where focus lands. */
export function Display(props: { trigger: JSX.Element; opened: boolean; label?: string; triggerClass?: string; side?: 'bottom' | 'top'; align?: 'start' | 'end'; languageFirst?: boolean }): JSX.Element {
    const changeLanguage = async (locale: string) => {
        try {
            if (me()) {
                await send('PATCH', '/me', { locale });
                await loadMe();
            }
            await applyLocale(locale);
        } catch (e) {
            notify({ title: problemText(e), kind: 'error' });
        }
    };
    const language = () => (
        <label class="ui-field">
            <span class="ui-label">{t('web.display.language')}</span>
            <select class="ui-input" data-ui="language" onChange={(e) => void changeLanguage(e.currentTarget.value)}>
                <For each={languages()?.languages ?? []}>
                    {(l) => (
                        <option value={l.locale} selected={catalog()?.locale === l.locale}>
                            {l.title}
                        </option>
                    )}
                </For>
            </select>
        </label>
    );
    return (
        <Popover trigger={props.trigger} label={t('web.display.title')} title={t('web.display.title')} openOnMount={props.opened} triggerClass={props.triggerClass ?? 'button ghost icon'} side={props.side} align={props.align}>
            <Show when={props.languageFirst}>{language()}</Show>
            <fieldset class="choices">
                <legend>{t('web.display.theme')}</legend>
                <For each={THEMES}>
                    {(value) => (
                        <label class="choice">
                            <input type="radio" name="theme" value={value} checked={theme() === value} onChange={() => setTheme(value)} />
                            {t(`web.display.theme.${value}`)}
                        </label>
                    )}
                </For>
            </fieldset>
            <Loading>
                <AccessChoices name="display" />
            </Loading>
            <Show when={!props.languageFirst}>{language()}</Show>
        </Popover>
    );
}
