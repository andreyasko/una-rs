'use client';

import { lazyAnimatedIcon } from 'app/ui/atoms/animated-icons/lazy';
import type { AnimatedIconDrawing, LazyAnimatedIconEntry } from 'app/ui/atoms/animated-icons/types';
import type { ComponentType } from 'react';

/** A registry value: an xymbols icon, a spec, a `lazyAnimatedIcon(() => import(...))` entry, or (legacy) a component. */
export type AnimatedIconRegistryValue = AnimatedIconDrawing | LazyAnimatedIconEntry | ComponentType<any>;

/**
 * Animated icons by resolved Lucide name (see animated-icons.md): xymbols' animated icons, with UNA's motions.
 * On web each entry is a loader: the page draws the static icon first and swaps in the animated one after
 * hydration. They share the engine's chunk (`animated-icons`, host.web.tsx), so they arrive together.
 */
export const animatedIcons: Record<string, AnimatedIconRegistryValue> = {
    House: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/house')),
    Compass: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/compass')),
    TvMinimalPlay: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/tv-minimal-play')),
    Store: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/store')),
    Shapes: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/shapes')),
    Calendar: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/calendar')),
    Bell: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/bell')),
    Info: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/info')),
    Mail: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/mail')),
    Menu: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/menu')),
    MessageCircleMore: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/message-circle-more')),
    UsersRound: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/users-round')),
    UserRound: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/user-round')),
    File: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/file')),
    FileText: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/file-text')),
    MessagesSquare: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/messages-square')),
    SquareCheck: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/square-check')),
    LayoutDashboard: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/layout-dashboard')),
    Search: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/search')),
    Plus: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/plus')),
    CircleStar: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/circle-star')),
    Image: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/image')),
    Hash: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/hash')),
    BookText: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/book-text')),
    Briefcase: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/briefcase')),
    ShoppingCart: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/shopping-cart')),
    Building: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/building')),
    Camera: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/camera')),
    Film: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/film')),
    BookOpenText: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/book-open-text')),
    CircleLetterC: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/circle-letter-c')),
    Handshake: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/handshake')),
    ShieldCheck: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/shield-check')),
    CircleGauge: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/circle-gauge')),
    QrCode: lazyAnimatedIcon(() => import(/* webpackChunkName: "animated-icons" */ 'xymbols-react/animated/qr-code')),
};
