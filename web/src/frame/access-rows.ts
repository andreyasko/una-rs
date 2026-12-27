/**
 * The three accessibility switches, as UNA's footer popup (`getAccessibilityMenu`) and NEO's: Increase contrast,
 * Reduce motion and Compact mode, each with its icon, what it shows now and what turning it does. The menus
 * (frame/display-tools.tsx) and the settings (frame/access.tsx) draw the same ones.
 */
import { lessMotion, moreContrast, setLessMotion, setMoreContrast } from '../app/access';
import { density, setDensity } from '../app/theme';
import type { GlyphName } from '../ui/glyphs';

export type AccessRow = { name: 'contrast' | 'motion' | 'density'; key: string; icon: GlyphName; on: () => boolean; turn: (on: boolean) => void };

export const ACCESS_ROWS: AccessRow[] = [
    { name: 'contrast', key: 'web.display.contrast', icon: 'contrast', on: moreContrast, turn: setMoreContrast },
    { name: 'motion', key: 'web.display.motion', icon: 'activity', on: lessMotion, turn: setLessMotion },
    { name: 'density', key: 'web.display.compact_mode', icon: 'rows-3', on: () => density() === 'compact', turn: (on) => setDensity(on ? 'compact' : 'standard') },
];
