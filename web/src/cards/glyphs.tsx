/**
 * Curated Lucide 1.66.0 inline SVG paths shared across card renderers (lazy with cards/blocks,
 * never part of the entry bundle). Attributes and paths match `macros.html` 1:1 for SSR snapshots.
 */
import { createMemo } from 'solid-js';
import type { JSX } from '@solidjs/web';

export type CardGlyphName =
    | 'pin'
    | 'check'
    | 'lock'
    | 'msg'
    | 'reply'
    | 'cal'
    | 'map'
    | 'clip'
    | 'play'
    | 'imgs'
    | 'eye'
    | 'users'
    | 'up'
    | 'down'
    | 'layout-grid'
    | 'megaphone'
    | 'messages-square'
    | 'sparkles'
    | 'palette'
    | 'code-xml'
    | 'smartphone'
    | 'calendar'
    | 'circle-question-mark'
    | 'star'
    | 'shield-check'
    | 'trending-up'
    | 'coffee'
    | 'wrench'
    | 'book-open'
    | 'flame'
    | 'hash'
    | 'folder';

const CATEGORY_GLYPHS: ReadonlySet<string> = new Set<CardGlyphName>([
    'layout-grid',
    'megaphone',
    'messages-square',
    'sparkles',
    'palette',
    'code-xml',
    'smartphone',
    'calendar',
    'circle-question-mark',
    'star',
    'shield-check',
    'trending-up',
    'coffee',
    'wrench',
    'book-open',
    'flame',
    'hash',
    'folder',
    'users',
    'pin',
    'lock',
    'check',
    'msg',
]);

export function categoryGlyph(name: string | null | undefined): CardGlyphName {
    return name && CATEGORY_GLYPHS.has(name) ? (name as CardGlyphName) : 'folder';
}

export function kindGlyph(kind: string): CardGlyphName {
    switch (kind) {
        case 'discussion':
            return 'msg';
        case 'photo':
        case 'album':
            return 'imgs';
        case 'video':
            return 'play';
        case 'file':
            return 'clip';
        case 'event':
            return 'cal';
        default:
            return 'msg';
    }
}

export function CardGlyph(props: { name: CardGlyphName; size?: number; class?: string }): JSX.Element {
    const size = props.size ?? 16;
    // Drawn again for another icon, not whenever what holds its name is read again.
    const name = createMemo(() => props.name);
    const render = (): JSX.Element => {
        switch (name()) {
            case 'pin':
                return (
                    <>
                        <path d="M12 17v5" />
                        <path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" />
                    </>
                );
            case 'check':
                return (
                    <>
                        <circle cx="12" cy="12" r="10" />
                        <path d="m16 9-5.5 5.5L8 12" />
                    </>
                );
            case 'lock':
                return (
                    <>
                        <rect width="18" height="11" x="3" y="11" rx="2" ry="2" />
                        <path d="M7 11V7a5 5 0 0 1 10 0v4" />
                    </>
                );
            case 'msg':
                return <path d="M22 17a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 21.286V5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2z" />;
            case 'reply':
                return (
                    <>
                        <path d="m15 10 5 5-5 5" />
                        <path d="M4 4v7a4 4 0 0 0 4 4h12" />
                    </>
                );
            case 'cal':
                return (
                    <>
                        <path d="M8 2v3" />
                        <path d="M16 2v3" />
                        <rect x="3" y="3" width="18" height="18" rx="2" />
                        <path d="M3 9h18" />
                        <path d="M8 13h.01" />
                        <path d="M12 13h.01" />
                        <path d="M16 13h.01" />
                        <path d="M8 17h.01" />
                        <path d="M12 17h.01" />
                        <path d="M16 17h.01" />
                    </>
                );
            case 'map':
                return (
                    <>
                        <path d="M20 10c0 4.993-5.539 10.193-7.399 11.799a1 1 0 0 1-1.202 0C9.539 20.193 4 14.993 4 10a8 8 0 0 1 16 0" />
                        <circle cx="12" cy="10" r="3" />
                    </>
                );
            case 'clip':
                return <path d="m16 6-8.414 8.586a2 2 0 0 0 2.829 2.829l8.414-8.586a4 4 0 1 0-5.657-5.657l-8.379 8.551a6 6 0 1 0 8.485 8.485l8.379-8.551" />;
            case 'play':
                return <path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z" />;
            case 'imgs':
                return (
                    <>
                        <path d="m22 11-1.296-1.296a2.4 2.4 0 0 0-3.408 0L11 16" />
                        <path d="M4 8a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2" />
                        <circle cx="13" cy="7" r="1" fill="currentColor" />
                        <rect x="8" y="2" width="14" height="14" rx="2" />
                    </>
                );
            case 'eye':
                return (
                    <>
                        <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0" />
                        <circle cx="12" cy="12" r="3" />
                    </>
                );
            case 'users':
                return (
                    <>
                        <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
                        <circle cx="9" cy="7" r="4" />
                        <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
                        <path d="M16 3.13a4 4 0 0 1 0 7.75" />
                    </>
                );
            case 'up':
                return <path d="M9 19a1 1 0 0 0 1 1h4a1 1 0 0 0 1-1v-6a1 1 0 0 1 1-1h3.293a.707.707 0 0 0 .5-1.207l-7.086-7.086a1 1 0 0 0-1.414 0l-7.086 7.086a.707.707 0 0 0 .5 1.207H8a1 1 0 0 1 1 1z" />;
            case 'down':
                return <path d="M9 5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v6a1 1 0 0 0 1 1h3.293a.707.707 0 0 1 .5 1.207l-7.086 7.086a1 1 0 0 1-1.414 0l-7.086-7.086a.707.707 0 0 1 .5-1.207H8a1 1 0 0 0 1-1z" />;
            case 'layout-grid':
                return (
                    <>
                        <rect width="7" height="7" x="3" y="3" rx="1" />
                        <rect width="7" height="7" x="14" y="3" rx="1" />
                        <rect width="7" height="7" x="14" y="14" rx="1" />
                        <rect width="7" height="7" x="3" y="14" rx="1" />
                    </>
                );
            case 'megaphone':
                return (
                    <>
                        <path d="M11 6a13 13 0 0 0 8.4-2.8A1 1 0 0 1 21 4v12a1 1 0 0 1-1.6.8A13 13 0 0 0 11 14H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z" />
                        <path d="M6 14a12 12 0 0 0 2.4 7.2 2 2 0 0 0 3.2-2.4A8 8 0 0 1 10 14" />
                        <path d="M8 6v8" />
                    </>
                );
            case 'messages-square':
                return (
                    <>
                        <path d="M16 10a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 14.286V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
                        <path d="M20 9a2 2 0 0 1 2 2v10.286a.71.71 0 0 1-1.212.502l-2.202-2.202A2 2 0 0 0 17.172 19H10a2 2 0 0 1-2-2v-1" />
                    </>
                );
            case 'sparkles':
                return (
                    <>
                        <path d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z" />
                        <path d="M20 2v4" />
                        <path d="M22 4h-4" />
                        <circle cx="4" cy="20" r="2" />
                    </>
                );
            case 'palette':
                return (
                    <>
                        <path d="M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z" />
                        <circle cx="13.5" cy="6.5" r=".5" fill="currentColor" />
                        <circle cx="17.5" cy="10.5" r=".5" fill="currentColor" />
                        <circle cx="6.5" cy="12.5" r=".5" fill="currentColor" />
                        <circle cx="8.5" cy="7.5" r=".5" fill="currentColor" />
                    </>
                );
            case 'code-xml':
                return (
                    <>
                        <path d="m18 16 4-4-4-4" />
                        <path d="m6 8-4 4 4 4" />
                        <path d="m14.5 4-5 16" />
                    </>
                );
            case 'smartphone':
                return (
                    <>
                        <rect width="14" height="20" x="5" y="2" rx="2" ry="2" />
                        <path d="M12 18h.01" />
                    </>
                );
            case 'calendar':
                return (
                    <>
                        <path d="M8 2v3" />
                        <path d="M16 2v3" />
                        <rect x="3" y="3" width="18" height="18" rx="2" />
                        <path d="M3 9h18" />
                    </>
                );
            case 'circle-question-mark':
                return (
                    <>
                        <circle cx="12" cy="12" r="10" />
                        <path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3" />
                        <path d="M12 17h.01" />
                    </>
                );
            case 'star':
                return <path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z" />;
            case 'shield-check':
                return (
                    <>
                        <path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" />
                        <path d="m9 12 2 2 4-4" />
                    </>
                );
            case 'trending-up':
                return (
                    <>
                        <path d="M16 7h6v6" />
                        <path d="m22 7-8.5 8.5-5-5L2 17" />
                    </>
                );
            case 'coffee':
                return (
                    <>
                        <path d="M10 2v2" />
                        <path d="M14 2v2" />
                        <path d="M16 8a1 1 0 0 1 1 1v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1h14a4 4 0 1 1 0 8h-1" />
                        <path d="M6 2v2" />
                    </>
                );
            case 'wrench':
                return <path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.106-3.105c.32-.322.863-.22.983.218a6 6 0 0 1-8.259 7.057l-7.91 7.91a1 1 0 0 1-2.999-3l7.91-7.91a6 6 0 0 1 7.057-8.259c.438.12.54.662.219.984z" />;
            case 'book-open':
                return (
                    <>
                        <path d="M12 5v16" />
                        <path d="M20.001 19A2 2 0 0022 17V5a2 2 0 00-1.999-2L16 3.002A5 5 0 0012 5a5 5 0 00-4-2H4a2 2 0 00-2 2v12a2 2 0 001.999 2H8a5 5 0 014 2 5 5 0 014-2z" />
                    </>
                );
            case 'flame':
                return <path d="M12 3q1 4 4 6.5t3 5.5a1 1 0 0 1-14 0 5 5 0 0 1 1-3 1 1 0 0 0 5 0c0-2-1.5-3-1.5-5q0-2 2.5-4" />;
            case 'hash':
                return (
                    <>
                        <line x1="4" x2="20" y1="9" y2="9" />
                        <line x1="4" x2="20" y1="15" y2="15" />
                        <line x1="10" x2="8" y1="3" y2="21" />
                        <line x1="16" x2="14" y1="3" y2="21" />
                    </>
                );
            case 'folder':
                return <path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" />;
        }
    };
    return (
        <svg
            class={props.class ?? 'card-glyph'}
            viewBox="0 0 24 24"
            width={size}
            height={size}
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            {render()}
        </svg>
    );
}
