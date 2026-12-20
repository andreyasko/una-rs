/**
 * The sidebar's Create button, under the site at its head: the add menu's
 * items (`GET /layout/navigation`'s `add`, UNA's Plus menu) in a menu whose
 * code its press loads (create-menu.tsx), as the account menu's does.
 * Words and an icon; the icon alone, square, where the sidebar is icons
 * alone. Nothing when the viewer can make nothing here (a guest, a site
 * that emptied the menu).
 *
 * It comes in the sidebar edge's chunk (rail-edge.tsx), as the navigation's
 * own chunk is in every first view's budget; nav.css keeps its room under
 * the head until it does, so nothing moves.
 */
import { createSignal, Show } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { failed, pressed } from '../app/chunks';
import type { t as T } from '../app/i18n';
import { navigation } from '../app/navigation';

// Handed over by the navigation's chunk rather than imported, as the edge's are.
type Deps = { t: typeof T; folded: () => boolean };

const menuCode = pressed(() => import('./create-menu'));

/** Lucide's `plus`, drawn here rather than in the navigation's icons (icons.gen.ts), which every first view loads. */
const Plus = (): JSX.Element => (
    <svg class="icon" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M5 12h14" />
        <path d="M12 5v14" />
    </svg>
);

export function Create(d: Deps): JSX.Element {
    const { t, folded } = d;
    const label = () => t('web.nav.create');
    const face = () => (
        <>
            <Plus />
            <span class="nav-label">{label()}</span>
        </>
    );
    // Pressed before its code came: the menu opens once it has, focus on its first item (or its last, by ArrowUp).
    const [opened, setOpened] = createSignal<'first' | 'last' | null>(null);
    const warm = () => void menuCode.get().catch(() => {});
    const open = (focus: 'first' | 'last') => void menuCode.get().then(() => setOpened(focus), failed);
    return (
        // An empty slot still stands between the head and the rows, so the room nav.css keeps is given back.
        <div class="rail-create-slot" data-ui="create-slot" hidden={!navigation()?.add?.items.length}>
            <Show when={navigation()?.add?.items.length}>
                <Show
                    when={opened() && menuCode.mod()}
                    fallback={
                        <button
                            type="button"
                            class="button primary rail-create"
                            aria-label={label()}
                            title={folded() ? label() : undefined}
                            aria-haspopup="menu"
                            aria-expanded="false"
                            data-ui="create-trigger"
                            onPointerEnter={warm}
                            onFocus={warm}
                            onClick={(e) => (e.preventDefault(), open('first'))}
                            onKeyDown={(e) => {
                                if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
                                e.preventDefault();
                                open(e.key === 'ArrowUp' ? 'last' : 'first');
                            }}
                        >
                            {face()}
                        </button>
                    }
                >
                    {(m) => {
                        const Menu = m().CreateMenu;
                        return <Menu trigger={face()} label={label()} opened={opened() ?? 'first'} />;
                    }}
                </Show>
            </Show>
        </div>
    );
}
