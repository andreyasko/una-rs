/**
 * Whether the top bar's sections fit beside the site and the tools: the bar says `data-sections="inline"` while
 * they do and `"below"` once they don't, and app.css gives them a row of their own under it then. Measured from
 * the parts' own widths (the sections' tabs don't shrink), so the answer is the same whichever row they are in,
 * and they come back into the bar as soon as it has room: a short menu stays inline on a tablet, a long one goes
 * below on a desktop. Phones hide the sections (app.css); the palette holds them there.
 */
export function fitSections(bar: HTMLElement): () => void {
    const px = (v: string) => parseFloat(v) || 0;
    const widthOf = (el: Element) => el.getBoundingClientRect().width;

    /** The sections' tabs side by side, with their gaps and the row's own padding and margins. */
    const sectionsWidth = (sections: HTMLElement): number => {
        const s = getComputedStyle(sections);
        const tabs = [...sections.children].filter((c) => c.classList.contains('u-tab'));
        const tabsWidth = tabs.reduce((sum, tab) => sum + widthOf(tab), 0);
        return tabsWidth + px(s.columnGap) * Math.max(0, tabs.length - 1) + px(s.paddingInlineStart) + px(s.paddingInlineEnd) + px(s.marginInlineStart) + px(s.marginInlineEnd);
    };

    const measure = () => {
        const sections = bar.querySelector<HTMLElement>(':scope > .sections');
        if (!sections) {
            delete bar.dataset.sections;
            return;
        }
        const b = getComputedStyle(bar);
        let need = px(b.paddingInlineStart) + px(b.paddingInlineEnd);
        let shown = 0;
        for (const child of bar.children) {
            const c = getComputedStyle(child);
            if (c.display === 'none' || c.position === 'absolute' || c.position === 'fixed') continue;
            shown++;
            if (child === sections) need += sectionsWidth(sections);
            else if (!child.classList.contains('grow')) need += widthOf(child) + px(c.marginInlineStart) + px(c.marginInlineEnd);
        }
        need += px(b.columnGap) * Math.max(0, shown - 1);
        const next = need <= bar.clientWidth ? 'inline' : 'below';
        if (bar.dataset.sections !== next) bar.dataset.sections = next;
    };

    // Any part's width may change: the bar's (the window), a tool's (the search field folding, a name arriving), a
    // tab's (the menu, the language). Each is watched; parts that come or go are watched as they come.
    const sizes = new ResizeObserver(measure);
    const watch = () => {
        sizes.disconnect();
        sizes.observe(bar);
        for (const child of bar.children) sizes.observe(child);
        for (const tab of bar.querySelectorAll(':scope > .sections > .u-tab')) sizes.observe(tab);
    };
    const parts = new MutationObserver(() => {
        watch();
        measure();
    });
    parts.observe(bar, { childList: true, subtree: true });
    watch();
    measure();
    return () => {
        sizes.disconnect();
        parts.disconnect();
    };
}
