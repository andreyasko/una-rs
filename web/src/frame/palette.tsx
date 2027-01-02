/**
 * The command palette (⌘K or Ctrl+K, or the search field in the bar): one
 * field over everything one goes to or does by name.
 *
 * - Go to: the navigation's items, from the site's menus, as the rail, the
 *   phone bar and the account menu have them for this viewer.
 * - Studio: for those who may open it, its areas they may open and every
 *   setting their parts open, by the words Configuration shows
 *   (src/studio/commands.ts, loaded only for them).
 * - People and groups: `GET /search/profiles` and `GET /groups?q=`, once
 *   two characters are typed (the API's minimum) and typing has paused for
 *   250 ms; a newer search cancels the one before.
 * - Actions: write a post, act as another of the account's profiles, the
 *   theme.
 * - Search: once the words can be searched, "All results for …", last, so
 *   Arrow Up from the field reaches it: the search page with them
 *   (docs/web-member-search.md). The palette jumps; the page answers.
 *
 * Choosing closes the palette; focus goes back to what had it, or to the
 * new page's heading after a navigation (frame/title.ts). A lazy chunk,
 * with UI SDK's command behind ui/command.tsx.
 */
import { createSignal, onCleanup } from 'solid-js';
import { useLocation, useNavigate } from '../app/router';
import type { JSX } from '@solidjs/web';
import { get, type Profile } from '../app/api';
import { profilePath } from '../app/embedded';
import { switchProfile } from '../app/auth';
import { t } from '../app/i18n';
import { navigation, type NavLink } from '../app/navigation';
import { notify } from '../app/notify';
import { problemText } from '../app/problems';
import { SEARCH_MIN_LENGTH } from '../app/search';
import { searchPath } from '../search/routes';
import { askOffered, offered, selling } from '../payments/api';
import { ROLES_PATH } from '../payments/routes';
import { SECTIONS } from '../settings/routes';
import { gate } from '../app/embedded';
import { answers } from '../app/gate';
import { me } from '../app/session';
import { canOpenStudio } from '../app/studio-access';
import { setTheme, type Theme } from '../app/theme';
import { CommandPalette, type CommandEntry, type CommandSection } from '../ui/command';
import { asked, closePalette, setAsked, typed } from './frame';
import { hrefOf, labelOf, sameAs, shownHere } from './links';
import { Icon } from './icon';

type Found = { people: CommandEntry[]; groups: CommandEntry[] };
type Group = { id: string; display_name: string; handle: string | null; member_count: number };

const glyphInitial = (name: string) => ([...name.trim()][0] ?? '?').toUpperCase();
const thumbIcon = (name: string, src: string | null | undefined, shape: 'circle' | 'tile') => () => (
    <span class={`ui-palette-thumb ${shape}`} aria-hidden="true">
        {src ? <img src={`${src}?size=thumb`} alt="" width="40" height="40" loading="lazy" /> : glyphInitial(name)}
    </span>
);

/** Long enough to search: counted in characters as una-rs counts them, so one emoji is one. */
const searchable = (q: string) => [...q.trim()].length >= SEARCH_MIN_LENGTH;

/** The palette as the frame holds it open (frame.tsx's `asked`), with what was typed while its code came. */
/** The search page's entry: a magnifier, as the field has. */
const Magnifier = () => (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
        <path d="m21 21-4.3-4.3M4 11a7 7 0 1 0 14 0 7 7 0 1 0-14 0" />
    </svg>
);

export function PaletteHost(): JSX.Element {
    const a = () => asked()!;
    return <Palette open={a().open} opener={a().opener} typed={typed()} onOpenChange={(next) => (next ? setAsked({ open: true, opener: a().opener }) : closePalette())} />;
}

export function Palette(props: { open: boolean; opener: Element | null; typed?: string; onOpenChange: (open: boolean) => void }): JSX.Element {
    const location = useLocation();
    const navigate = useNavigate();
    const inStudio = () => (location.pathname === '/studio' || location.pathname.startsWith('/studio/')) && canOpenStudio(me());
    // Whether payments have entries here; asked once for the tab.
    if (me()) void askOffered(me()!.account.id);
    const icon = (name: string) => () => <Icon name={name} />;

    const goTo = (): CommandEntry[] => {
        const n = navigation();
        const links: NavLink[] = [];
        for (const link of [...(n?.rail.items ?? []), ...(n?.bar.items ?? []), ...(n?.account.items ?? [])]) {
            if (shownHere(link) && hrefOf(link) !== null && !links.some((l) => sameAs(l, link))) links.push(link);
        }
        const list: CommandEntry[] = links.map((l) => ({ value: `go:${hrefOf(l)}`, label: labelOf(l), icon: icon(l.icon ?? ''), keywords: [hrefOf(l)!] }));
        // Settings' sections, by their words (password, two-factor, sessions, the providers' names), where the app has them.
        const g = gate();
        for (const s of me() ? SECTIONS : []) {
            if (g && !answers(g.member_routes, s.path)) continue;
            // Payments only where there is something to buy or to show; the roles on sale beside it.
            if (s.id === 'payments' && !offered(me()!.account.id)) continue;
            list.push({ value: `go:${s.path}`, label: t(s.label), icon: icon(s.icon), keywords: [s.path, ...t(s.keywords).split(',').map((w) => w.trim())] });
        }
        if (me() && selling(me()!.account.id) && (!g || answers(g.member_routes, ROLES_PATH))) {
            list.push({ value: `go:${ROLES_PATH}`, label: t('web.payments.roles.title'), icon: icon('star'), keywords: [ROLES_PATH, ...t('web.payments.roles.keywords').split(',').map((w) => w.trim())] });
        }
        return list;
    };

    // Studio's areas and settings: only for those who may open it, and only then is its code loaded.
    const [studio, setStudio] = createSignal<CommandEntry[]>([]);
    let studioFocus: ((id: string) => void) | null = null;
    const aborts = new AbortController();
    onCleanup(() => aborts.abort());
    if (canOpenStudio(me())) {
        void import('../studio/commands').then(async (m) => {
            const areas = m.areaCommands().map((c) => ({ value: `go:${c.href}`, label: c.label, keywords: c.keywords, icon: icon('layout-grid') }));
            setStudio(areas);
            const settings = await m.settingsCommands(aborts.signal).catch(() => []);
            setStudio([...areas, ...settings.map((c) => ({ value: c.field ? `field:${c.href}#${c.field}` : `go:${c.href}#settings`, label: c.label, hint: c.hint, keywords: c.keywords, icon: icon('sliders-horizontal') }))]);
            studioFocus = m.focusField;
        }, () => {});
    }

    const actions = (): CommandEntry[] => {
        const m = me();
        const list: CommandEntry[] = [];
        if (inStudio()) {
            list.push({ value: 'go:/', label: t('web.studio.back_to_site'), icon: icon('house') });
        } else {
            if (m) list.push({ value: 'go:/posts/new', label: t('menu.new_post'), icon: icon('square-pen') });
            for (const p of m && m.profiles.length > 1 ? m.profiles : []) {
                if (p.id !== m!.active_profile_id) list.push({ value: `switch:${p.id}`, label: t('web.palette.switch', { name: p.display_name }), hint: p.handle ? '@' + p.handle : undefined, icon: icon('arrow-left-right') });
            }
        }
        for (const theme of ['light', 'dark', 'system'] as Theme[]) {
            list.push({ value: `theme:${theme}`, label: t('web.palette.theme', { theme: t(`web.display.theme.${theme}`) }), keywords: [t('web.display.theme')], icon: icon('sun-moon') });
        }
        return list;
    };

    // People and groups, as typing pauses.
    const [found, setFound] = createSignal<Found>({ people: [], groups: [] });
    const [status, setStatus] = createSignal<'idle' | 'loading' | 'error'>('idle');
    let timer: ReturnType<typeof setTimeout> | undefined;
    let running: AbortController | null = null;
    onCleanup(() => {
        clearTimeout(timer);
        running?.abort();
    });
    // The words searched for, for "All results for …": set with what they found, so the entry comes after it in
    // the list as the command counts its items too, and Arrow Up from the field reaches it.
    const [words, setWords] = createSignal('');
    const search = (query: string) => {
        clearTimeout(timer);
        running?.abort();
        const q = query.trim();
        setWords('');
        if (inStudio() || !searchable(q)) {
            setFound({ people: [], groups: [] });
            setStatus('idle');
            return;
        }
        setStatus('loading');
        timer = setTimeout(async () => {
            const mine = (running = new AbortController());
            const query = encodeURIComponent(q);
            try {
                const [people, groups] = await Promise.all([
                    get<Profile[]>(`/search/profiles?q=${query}`, mine.signal),
                    get<{ items: Group[] }>(`/groups?q=${query}&limit=5`, mine.signal),
                ]);
                if (mine.signal.aborted) return;
                setFound({
                    people: people.slice(0, 8).map((p) => ({
                        value: `go:${profilePath(p)}`,
                        label: p.display_name,
                        hint: p.handle ? '@' + p.handle : undefined,
                        found: true,
                        icon: thumbIcon(p.display_name, p.avatar, 'circle'),
                    })),
                    groups: groups.items.map((g) => ({
                        value: `go:/groups/${g.id}`,
                        label: g.display_name,
                        hint: g.handle ? '@' + g.handle : undefined,
                        found: true,
                        icon: thumbIcon(g.display_name, null, 'tile'),
                    })),
                });
                setWords(q);
                setStatus('idle');
            } catch (e) {
                if (mine.signal.aborted || (e as Error).name === 'AbortError') return;
                setWords(q);
                setStatus('error');
            }
        }, 250);
    };

    const sections = (): CommandSection[] =>
        inStudio()
            ? [
                  { label: t('menu.studio'), items: studio() },
                  { label: t('web.palette.actions'), items: actions() },
              ]
            : [
                  { label: t('web.palette.go'), items: goTo() },
                  { label: t('web.palette.people'), items: found().people },
                  { label: t('web.palette.groups'), items: found().groups },
                  { label: t('menu.studio'), items: studio() },
                  { label: t('web.palette.actions'), items: actions() },
                  {
                      label: t('web.palette.search'),
                      items: words() ? [{ value: `go:${searchPath(words())}`, label: t('web.palette.search_all', { query: words() }), found: true, icon: () => <Magnifier /> }] : [],
                  },
              ];

    const run = (value: string) => {
        const at = value.indexOf(':');
        const kind = value.slice(0, at);
        const arg = value.slice(at + 1);
        props.onOpenChange(false);
        if (kind === 'go') {
            const href = arg.replace(/#settings$/, '');
            if (/^https?:/i.test(href)) window.open(href, '_blank', 'noopener');
            else navigate(href);
        } else if (kind === 'field') {
            const [href, field] = arg.split('#');
            navigate(href!);
            studioFocus?.(field!);
        } else if (kind === 'switch') {
            switchProfile(arg).then(
                () => notify({ title: t('web.account.switched'), kind: 'success' }),
                (e) => notify({ title: problemText(e), kind: 'error' }),
            );
        } else if (kind === 'theme') setTheme(arg as Theme);
    };

    return (
        <CommandPalette
            open={props.open}
            onOpenChange={props.onOpenChange}
            finalFocus={props.opener}
            sections={sections()}
            status={status()}
            onQuery={search}
            searchable={searchable}
            typed={props.typed}
            onRun={run}
            text={{
                title: inStudio() ? t('web.studio.search_title') : t('web.palette.title'),
                input: inStudio() ? t('web.studio.search_title') : t('web.palette.input'),
                placeholder: inStudio() ? t('web.studio.search_placeholder') : t('web.palette.placeholder'),
                searching: t('web.palette.searching'),
                failed: t('web.palette.failed'),
                prompt: t('web.palette.min'),
                count: (n) => t('web.palette.count', { count: n }),
                empty: (q) => t('web.palette.empty', { query: q }),
                pending: t('web.pending'),
            }}
        />
    );
}
