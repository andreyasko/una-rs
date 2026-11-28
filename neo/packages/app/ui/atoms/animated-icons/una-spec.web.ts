import type { AnimatedIconComponent, AnimatedIconSpec } from './types';

/** Web: an xymbols animated icon made from a spec (a fork's `customization/animated-icons`). */
export async function fromUnaSpec(spec: AnimatedIconSpec): Promise<AnimatedIconComponent> {
    const { createUnaIcon } = await import(/* webpackChunkName: "animated-icons-specs" */ 'xymbols-react/animated');
    return createUnaIcon(spec);
}
