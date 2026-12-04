/**
 * The few Lucide icons the wrappers draw (lucide-static 1.66.0, ISC,
 * https://lucide.dev/license), inline so they load with the wrappers and
 * not with the first load's set (frame/icons.gen.ts).
 */
import type { JSX } from '@solidjs/web';

const PATHS = {
    'chevron-down': () => <path d="m6 9 6 6 6-6" />,
    'chevron-left': () => <path d="m15 18-6-6 6-6" />,
    'chevron-right': () => <path d="m9 18 6-6-6-6" />,
    calendar: () => (
        <>
            <path d="M8 2v4" />
            <path d="M16 2v4" />
            <rect width="18" height="18" x="3" y="4" rx="2" />
            <path d="M3 10h18" />
        </>
    ),
    check: () => <path d="M20 6 9 17l-5-5" />,
    'circle-check': () => (
        <>
            <circle cx="12" cy="12" r="10" />
            <path d="m9 12 2 2 4-4" />
        </>
    ),
    info: () => (
        <>
            <circle cx="12" cy="12" r="10" />
            <path d="M12 16v-4" />
            <path d="M12 8h.01" />
        </>
    ),
    eye: () => (
        <>
            <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0" />
            <circle cx="12" cy="12" r="3" />
        </>
    ),
    'eye-off': () => (
        <>
            <path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49" />
            <path d="M14.084 14.158a3 3 0 0 1-4.242-4.242" />
            <path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143" />
            <path d="m2 2 20 20" />
        </>
    ),
} satisfies Record<string, () => JSX.Element>;

export type GlyphName = keyof typeof PATHS;

export function Glyph(props: { name: GlyphName; size?: number }): JSX.Element {
    return (
        <svg
            class="ui-glyph"
            viewBox="0 0 24 24"
            width={props.size ?? 18}
            height={props.size ?? 18}
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            {PATHS[props.name]()}
        </svg>
    );
}
