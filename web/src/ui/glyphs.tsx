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
    plus: () => <path d="M5 12h14M12 5v14" />,
    minus: () => <path d="M5 12h14" />,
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
    'arrow-left': () => (
        <>
            <path d="m12 19-7-7 7-7" />
            <path d="M19 12H5" />
        </>
    ),
    shield: () => <path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" />,
    'log-out': () => (
        <>
            <path d="m16 17 5-5-5-5" />
            <path d="M21 12H9" />
            <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
        </>
    ),
    // The display tools' menus (frame/display-tools.tsx): the themes, and the accessibility switches.
    sun: () => (
        <>
            <circle cx="12" cy="12" r="4" />
            <path d="M12 2v2M12 20v2m-7.07-17.07 1.41 1.41m11.32 11.32 1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" />
        </>
    ),
    moon: () => <path d="M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401" />,
    monitor: () => (
        <>
            <rect width="20" height="14" x="2" y="3" rx="2" />
            <path d="M8 21h8M12 17v4" />
        </>
    ),
    contrast: () => (
        <>
            <circle cx="12" cy="12" r="10" />
            <path d="M12 18a6 6 0 0 0 0-12v12z" />
        </>
    ),
    activity: () => <path d="M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2" />,
    'rows-3': () => (
        <>
            <rect width="18" height="18" x="3" y="3" rx="2" />
            <path d="M21 9H3M21 15H3" />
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
