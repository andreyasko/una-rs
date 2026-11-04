/**
 * A Lucide glyph from `lucide-static` (an SVG string), drawn in the current
 * text colour. Size it with classes, for example `size-5`.
 */
export function Glyph({ svg, className = 'size-5' }: { svg: string; className?: string }) {
    // Static strings from lucide-static, never user input.
    return <span aria-hidden="true" className={`glyph inline-block shrink-0 ${className}`} dangerouslySetInnerHTML={{ __html: svg }} />;
}
