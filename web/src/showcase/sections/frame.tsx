/**
 * The frame's footer (`frame/footer.tsx`) as the app draws it under every page, with the site's footer menu
 * (`GET /layout/navigation`'s `footer`): the full footer guests see, the quiet line members see, and the language
 * switcher a site serving two or more languages adds (this site's menu with a second language, so it can be tried
 * here). Off is a choice in Studio's Navigation, and a list that loads more as it is scrolled hides it until it ends.
 */
import { For } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { navigation, type FooterStyle, type NavItem } from '../../app/navigation';
import { SiteFooter } from '../../frame/footer';
import { Specimen, type SpecimenMeta } from '../specimen';

const item = (id: string, label: string, label_key: string | null, target: Record<string, unknown>, extra: Record<string, unknown> = {}): NavItem =>
    ({ id, label, label_key, icon: null, target, emphasis: 'default', count: null, children: [], ...extra }) as unknown as NavItem;

/** UNA's sys_footer, for a server that answers none. */
const FALLBACK: NavItem[] = [
    item('about', 'About', 'menu.about', { type: 'route', path: '/about' }),
    item('terms', 'Terms', 'menu.terms', { type: 'route', path: '/terms' }),
    item('privacy', 'Privacy', 'menu.privacy', { type: 'route', path: '/privacy' }),
    item('copyright', 'Copyright', 'menu.copyright', { type: 'copyright' }),
    item('powered', 'Powered by UNA', 'menu.powered_by', { type: 'powered_by' }),
];

const items = (): NavItem[] => navigation()?.footer?.items ?? FALLBACK;
/** The same menu with the language switcher a second language brings, before the UNA logo. */
const withLanguage = (): NavItem[] => {
    const list = items().filter((i) => (i.target as { action?: string }).action !== 'switch_language');
    const language = item('language', 'Language', 'menu.switch_language', { type: 'action', action: 'switch_language' }, { locales: ['en', 'ru'] });
    const at = list.findIndex((i) => i.target.type === 'powered_by');
    return at < 0 ? [...list, language] : [...list.slice(0, at), language, ...list.slice(at)];
};

const CASES: { style: FooterStyle; title: string; note: string; items: () => NavItem[] }[] = [
    { style: 'full', title: 'Full · guests', note: "The site's mark and name over the links, the copyright line and the UNA logo at the end.", items },
    { style: 'compact', title: 'Compact · members', note: 'One quiet line: the account menu repeats the links.', items },
    { style: 'compact', title: 'Compact, two languages', note: 'The language opens the display settings, where it is chosen with the theme.', items: withLanguage },
];

function FooterCases(): JSX.Element {
    return (
        <div class="ui-specimen-stack ui-footer-specimens">
            <For each={CASES}>
                {(c) => (
                    <section class="ui-footer-case" data-ui="footer-specimen" data-style={c.style}>
                        <p class="ui-specimen-row">
                            <span class="chip">{c.title}</span>
                            <span class="ui-compare-note">{c.note}</span>
                        </p>
                        <div class="ui-footer-frame">
                            <SiteFooter style={c.style} items={c.items()} />
                        </div>
                    </section>
                )}
            </For>
            <p class="ui-compare-note">
                Off: Studio → Navigation → Footer, per audience. A feed or list that loads more as it is scrolled marks itself <code>data-endless</code> while there is more, and the
                messenger <code>data-footer="off"</code>: the footer steps aside until the list ends.
            </p>
        </div>
    );
}

export const FRAME_SPECIMENS: SpecimenMeta[] = [
    {
        id: 'frame-footer',
        section: 'frame',
        title: 'Site footer',
        description: "UNA's sys_footer under every page: the footer menu's links, the copyright line and the tools. Guests see the full footer, members a quiet line; Studio sets either, or off.",
        source: 'frame/footer.tsx',
        tags: ['footer', 'sys_footer', 'navigation', 'copyright', 'language', 'powered by'],
        render: () => (
            <Specimen id="frame-footer" title="Site footer" description="Full for guests, compact for members, off where Studio says or while a list loads more." source="frame/footer.tsx" tags={['footer', 'navigation']}>
                <FooterCases />
            </Specimen>
        ),
    },
];
