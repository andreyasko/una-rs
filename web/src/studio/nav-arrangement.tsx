/**
 * The `navigation` group's layouts (`member`, `guest`): for each audience,
 * which way the navigation runs on desktops, tablets and phones, whether
 * phones have the bar at the bottom, and how much of the site's footer it
 * sees (`member_footer`, `guest_footer`: full, compact or off) and how wide its header is (`member_header`,
 * `guest_header`: contained or full). A grid of segmented controls, one per
 * screen and audience, and the page each audience gets at `/` (`member_home`, `guest_home`: the dashboard, the
 * feed or the landing), rather than six selects, so the whole arrangement
 * reads at a glance, as UNA's Designer sets a page type for visitors and
 * one for members. Every word is the catalog's (`form.navigation.*`).
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { t } from '../app/i18n';
import { Segmented } from '../ui/segmented';
import { InlineSwitch } from '../ui/switch';
import type { Json } from './schema-form';

const AUDIENCES = ['member', 'guest'] as const;
const SCREENS = ['desktop', 'tablet', 'phone'] as const;
type Audience = (typeof AUDIENCES)[number];
type Arrangement = { desktop: string; tablet: string; phone: string; phone_bar: boolean };

/** What the group stores for an audience, or its default when it has none (`NavArrangement` in una-layout). */
function arrangementOf(value: Record<string, Json>, who: Audience): Arrangement {
    const fallback: Arrangement =
        who === 'member'
            ? { desktop: 'vertical', tablet: 'vertical', phone: 'vertical', phone_bar: true }
            : { desktop: 'horizontal', tablet: 'horizontal', phone: 'horizontal', phone_bar: false };
    const stored = value[who];
    return stored && typeof stored === 'object' && !Array.isArray(stored) ? { ...fallback, ...(stored as Partial<Arrangement>) } : fallback;
}

/** The footer each audience sees by default (`FooterStyle` in una-layout): guests the full one, members a quiet line. */
const footerOf = (value: Record<string, Json>, who: Audience): string => {
    const stored = value[`${who}_footer`];
    return typeof stored === 'string' ? stored : who === 'member' ? 'compact' : 'full';
};

/** The header each audience has by default (`HeaderWidth` in una-layout): guests a website's column, members full width. */
const headerOf = (value: Record<string, Json>, who: Audience): string => {
    const stored = value[`${who}_header`];
    return typeof stored === 'string' ? stored : who === 'member' ? 'full' : 'contained';
};

/** The page each audience gets at `/` by default (`NavigationSettings` in una-layout): members the dashboard, guests the landing. */
const homeOf = (value: Record<string, Json>, who: Audience): string => {
    const stored = value[`${who}_home`];
    return typeof stored === 'string' ? stored : who === 'member' ? '/dashboard' : '/home';
};

export function NavArrangementEditor(props: { value: Record<string, Json>; onChange: (v: Record<string, Json>) => void }): JSX.Element {
    const set = (who: Audience, patch: Partial<Arrangement>) => props.onChange({ ...props.value, [who]: { ...arrangementOf(props.value, who), ...patch } });
    const footers = () => (['full', 'compact', 'none'] as const).map((value) => ({ value, label: t(`form.navigation.footer.${value}`) }));
    const headers = () => (['contained', 'full'] as const).map((value) => ({ value, label: t(`form.navigation.header.${value}`) }));
    const homes = () =>
        (
            [
                ['/dashboard', 'dashboard'],
                ['/feed', 'feed'],
                ['/home', 'landing'],
            ] as const
        ).map(([value, word]) => ({ value, label: t(`form.navigation.home.${word}`) }));
    const orientations = () => [
        { value: 'vertical', label: t('form.navigation.vertical') },
        { value: 'horizontal', label: t('form.navigation.horizontal') },
    ];
    return (
        <fieldset class="nav-arrangement" data-ui="nav-arrangement">
            <legend>{t('form.navigation.arrangement')}</legend>
            <p class="muted small">{t('form.navigation.arrangement.help')}</p>
            <div class="nav-arrangement-grid" role="presentation">
                <span />
                <For each={AUDIENCES}>{(who) => <span class="nav-arrangement-head">{t(`form.navigation.${who}`)}</span>}</For>
                <For each={SCREENS}>
                    {(screen) => (
                        <>
                            <span class="nav-arrangement-screen">{t(`form.navigation.${screen}`)}</span>
                            <For each={AUDIENCES}>
                                {(who) => (
                                    <Segmented
                                        label={`${t(`form.navigation.${who}`)}: ${t(`form.navigation.${screen}`)}`}
                                        ui={`nav-arrangement-${who}-${screen}`}
                                        options={orientations()}
                                        value={arrangementOf(props.value, who)[screen]}
                                        onValueChange={(v) => set(who, { [screen]: v })}
                                    />
                                )}
                            </For>
                        </>
                    )}
                </For>
                <span class="nav-arrangement-screen">{t('form.navigation.phone_bar')}</span>
                <For each={AUDIENCES}>
                    {(who) => (
                        <InlineSwitch
                            label={`${t(`form.navigation.${who}`)}: ${t('form.navigation.phone_bar')}`}
                            ui={`nav-arrangement-${who}-phone-bar`}
                            checked={arrangementOf(props.value, who).phone_bar}
                            onChange={(on) => set(who, { phone_bar: on })}
                        />
                    )}
                </For>
                <span class="nav-arrangement-screen">{t('form.navigation.home')}</span>
                <For each={AUDIENCES}>
                    {(who) => (
                        <Segmented
                            label={`${t(`form.navigation.${who}`)}: ${t('form.navigation.home')}`}
                            ui={`nav-arrangement-${who}-home`}
                            options={homes()}
                            value={homeOf(props.value, who)}
                            onValueChange={(v) => props.onChange({ ...props.value, [`${who}_home`]: v })}
                        />
                    )}
                </For>
                <span class="nav-arrangement-screen">{t('form.navigation.header')}</span>
                <For each={AUDIENCES}>
                    {(who) => (
                        <Segmented
                            label={`${t(`form.navigation.${who}`)}: ${t('form.navigation.header')}`}
                            ui={`nav-arrangement-${who}-header`}
                            options={headers()}
                            value={headerOf(props.value, who)}
                            onValueChange={(v) => props.onChange({ ...props.value, [`${who}_header`]: v })}
                        />
                    )}
                </For>
                <span class="nav-arrangement-screen">{t('form.navigation.footer')}</span>
                <For each={AUDIENCES}>
                    {(who) => (
                        <Segmented
                            label={`${t(`form.navigation.${who}`)}: ${t('form.navigation.footer')}`}
                            ui={`nav-arrangement-${who}-footer`}
                            options={footers()}
                            value={footerOf(props.value, who)}
                            onValueChange={(v) => props.onChange({ ...props.value, [`${who}_footer`]: v })}
                        />
                    )}
                </For>
            </div>
            <p class="muted small">{t('form.navigation.phone_bar.help')}</p>
            <p class="muted small">{t('form.navigation.home.help')}</p>
            <p class="muted small">{t('form.navigation.header.help')}</p>
            <p class="muted small">{t('form.navigation.footer.help')}</p>
        </fieldset>
    );
}
