import type { Schemas } from './api';

export type PageWidth = 'narrow' | 'standard' | 'wide' | 'full';

/**
 * How wide a page is (app.css's `data-width`): what its design sets, else by the columns it shows, as
 * crates/una-web/src/public/mod.rs has it for guests: columns beside the content take the wide page.
 */
export function pageWidth(design: Pick<Schemas['PageDesign'], 'width'> | null | undefined, layout: string): PageWidth {
    const set = design?.width;
    if (set && set !== 'auto') return set;
    return layout === 'single' ? 'narrow' : 'wide';
}
