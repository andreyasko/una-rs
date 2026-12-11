/**
 * Cross-platform control contract helpers for `variant` × `surface` and optional
 * lazy WebGL Liquid Glass enhancement (for example `liquidglass.onemorethink.dev`).
 *
 * Keeping this module outside the first-load entry guarantees 0 bytes of WebGL or
 * Liquid Glass JS enter the 50 KB first-load / guest SSR budget; CSS glass in
 * `controls.css` is always the zero-JS baseline.
 */

export type ButtonVariant = 'secondary' | 'primary' | 'ghost' | 'danger' | 'link';
export type ButtonSize = 'mini' | 'small' | 'regular' | 'large' | 'xlarge';
export type ButtonSurface = 'default' | 'floating';
export type FloatingMaterial = 'css' | 'liquid';

export interface ButtonClassOptions {
    variant?: ButtonVariant;
    size?: ButtonSize;
    surface?: ButtonSurface;
    icon?: boolean;
    pill?: boolean;
    wide?: boolean;
    extra?: string;
}

/** Build the canonical `controls.css` class string for both `<button>` and `<a class="button">`. */
export function buttonClass(opts: ButtonClassOptions = {}): string {
    const parts = ['button'];
    if (opts.variant && opts.variant !== 'secondary') parts.push(opts.variant);
    if (opts.size && opts.size !== 'regular') parts.push(opts.size);
    if (opts.surface === 'floating' && opts.variant !== 'link') parts.push('floating');
    if (opts.icon) parts.push('icon');
    if (opts.pill) parts.push('pill');
    if (opts.wide) parts.push('wide');
    if (opts.extra) parts.push(opts.extra);
    return parts.join(' ');
}

export type LiquidGlassCleanup = () => void;
export type LiquidGlassEnhancer = (el: HTMLElement) => LiquidGlassCleanup | void;

let registeredEnhancer: LiquidGlassEnhancer | null = null;

/**
 * Register a lazily loaded WebGL Liquid Glass enhancer (for example a thin adapter
 * around `liquidglass.onemorethink.dev`). Sites and apps opt in after first paint so
 * guest SSR and low-power devices stay on the zero-JS CSS baseline.
 */
export function registerLiquidGlassEnhancer(enhancer: LiquidGlassEnhancer | null): void {
    registeredEnhancer = enhancer;
}

/** Whether the current browser environment can safely upgrade `floating` chrome to WebGL Liquid Glass. */
export function supportsLiquidGlass(): boolean {
    if (typeof window === 'undefined' || typeof document === 'undefined') return false;
    const root = document.documentElement;
    if (root.getAttribute('data-contrast') === 'more' || root.getAttribute('data-motion') === 'reduce') return false;
    if (window.matchMedia('(prefers-reduced-transparency: reduce)').matches) return false;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return false;
    if (window.matchMedia('(prefers-contrast: more)').matches && root.getAttribute('data-contrast') !== 'less') return false;
    if (window.matchMedia('(forced-colors: active)').matches) return false;
    try {
        const canvas = document.createElement('canvas');
        return Boolean(canvas.getContext('webgl2') || canvas.getContext('webgl'));
    } catch {
        return false;
    }
}

/** Resolve effective floating material, automatically degrading to `'css'` when accessibility or GPU checks disallow `'liquid'`. */
export function resolveFloatingMaterial(preferred: FloatingMaterial): FloatingMaterial {
    if (preferred !== 'liquid') return 'css';
    return supportsLiquidGlass() ? 'liquid' : 'css';
}

/** Attach the registered liquid glass enhancer to a floating element when eligible. */
export function enhanceFloatingElement(el: HTMLElement, preferred: FloatingMaterial = 'css'): LiquidGlassCleanup {
    if (resolveFloatingMaterial(preferred) !== 'liquid' || !registeredEnhancer) {
        el.dataset.floatingMaterial = 'css';
        return () => {};
    }
    el.dataset.floatingMaterial = 'liquid';
    const cleanup = registeredEnhancer(el);
    return () => {
        cleanup?.();
        delete el.dataset.floatingMaterial;
    };
}
