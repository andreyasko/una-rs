/**
 * The faces of the display tools (frame/display-tools.tsx) in the footer and the account menu's foot: Lucide's
 * globe, eclipse, sun, moon and accessibility, drawn here so the footer's plain chunk doesn't carry the icon set.
 * The theme's face is the theme in use: all three are drawn and app.css shows the one `<html data-theme>` names,
 * which the inline script sets before paint, so una-rs's HTML and the app show the same one.
 */
import type { JSX } from '@solidjs/web';

const Svg = (props: { children: JSX.Element; for?: string }) => (
    <svg
        class={props.for ? 'icon theme-glyph' : 'icon'}
        data-for={props.for}
        viewBox="0 0 24 24"
        width="20"
        height="20"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
    >
        {props.children}
    </svg>
);

export const GlobeIcon = () => (
    <Svg>
        <circle cx="12" cy="12" r="10" />
        <path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20M2 12h20" />
    </Svg>
);

/** The theme in use: the system's (eclipse), light (sun) or dark (moon). */
export const ThemeIcon = () => (
    <>
        <Svg for="system">
            <circle cx="12" cy="12" r="10" />
            <path d="M12 2a7 7 0 1 0 10 10" />
        </Svg>
        <Svg for="light">
            <circle cx="12" cy="12" r="4" />
            <path d="M12 2v2M12 20v2m-7.07-17.07 1.41 1.41m11.32 11.32 1.41 1.41M2 12h2m16 0h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" />
        </Svg>
        <Svg for="dark">
            <path d="M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401" />
        </Svg>
    </>
);

export const AccessIcon = () => (
    <Svg>
        <circle cx="16" cy="4" r="1" />
        <path d="m18 19 1-7-6 1M5 8l3-3 5.5 3-2.36 3.5M4.24 14.5a5 5 0 0 0 6.88 6M13.76 17.5a5 5 0 0 0-6.88-6" />
    </Svg>
);
