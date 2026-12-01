/**
 * Display settings in a popover: light, dark or the system's, the density,
 * Increase contrast and Reduce motion (frame/access.tsx), and the
 * language. A member's language is their account's (`PATCH /me`); a guest's
 * is kept in this browser. Loaded on intent, with UI SDK's popover.
 */
import { For, lazy, Loading } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Popover } from '../ui/popover';
import { send } from '../app/send';
import { applyLocale, catalog, languages, t } from '../app/i18n';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { loadMe, me } from '../app/session';
import { density, setDensity, setTheme, theme, type Density, type Theme } from '../app/theme';

// Its own chunk, loaded from here and from Settings, so the first load names neither.
const AccessChoices = lazy(() => import('./access').then((m) => ({ default: m.AccessChoices })));

const THEMES: Theme[] = ['system', 'light', 'dark'];
const DENSITIES: Density[] = ['standard', 'compact'];

export function Display(props: { trigger: JSX.Element; opened: boolean }): JSX.Element {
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
    return (
        <Popover trigger={props.trigger} label={t('web.display.title')} title={t('web.display.title')} openOnMount={props.opened} triggerClass="button ghost icon">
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
            <fieldset class="choices">
                <legend>{t('web.display.density')}</legend>
                <For each={DENSITIES}>
                    {(value) => (
                        <label class="choice">
                            <input type="radio" name="density" value={value} checked={density() === value} onChange={() => setDensity(value)} />
                            {t(`web.display.density.${value}`)}
                        </label>
                    )}
                </For>
            </fieldset>
            <Loading>
                <AccessChoices name="display" />
            </Loading>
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
        </Popover>
    );
}
