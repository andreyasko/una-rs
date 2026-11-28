'use client';

import type { AnimatedIconDrawing, LazyAnimatedIconEntry } from 'app/ui/atoms/animated-icons/types';
import type { ComponentType } from 'react';
import HouseIcon from 'xymbols-react-native/animated/house';
import CompassIcon from 'xymbols-react-native/animated/compass';
import TvMinimalPlayIcon from 'xymbols-react-native/animated/tv-minimal-play';
import StoreIcon from 'xymbols-react-native/animated/store';
import ShapesIcon from 'xymbols-react-native/animated/shapes';
import CalendarIcon from 'xymbols-react-native/animated/calendar';
import BellIcon from 'xymbols-react-native/animated/bell';
import InfoIcon from 'xymbols-react-native/animated/info';
import MailIcon from 'xymbols-react-native/animated/mail';
import MenuIcon from 'xymbols-react-native/animated/menu';
import MessageCircleMoreIcon from 'xymbols-react-native/animated/message-circle-more';
import UsersRoundIcon from 'xymbols-react-native/animated/users-round';
import UserRoundIcon from 'xymbols-react-native/animated/user-round';
import FileIcon from 'xymbols-react-native/animated/file';
import FileTextIcon from 'xymbols-react-native/animated/file-text';
import MessagesSquareIcon from 'xymbols-react-native/animated/messages-square';
import SquareCheckIcon from 'xymbols-react-native/animated/square-check';
import LayoutDashboardIcon from 'xymbols-react-native/animated/layout-dashboard';
import SearchIcon from 'xymbols-react-native/animated/search';
import PlusIcon from 'xymbols-react-native/animated/plus';
import CircleStarIcon from 'xymbols-react-native/animated/circle-star';
import ImageIcon from 'xymbols-react-native/animated/image';
import HashIcon from 'xymbols-react-native/animated/hash';
import BookTextIcon from 'xymbols-react-native/animated/book-text';
import BriefcaseIcon from 'xymbols-react-native/animated/briefcase';
import ShoppingCartIcon from 'xymbols-react-native/animated/shopping-cart';
import BuildingIcon from 'xymbols-react-native/animated/building';
import CameraIcon from 'xymbols-react-native/animated/camera';
import FilmIcon from 'xymbols-react-native/animated/film';
import BookOpenTextIcon from 'xymbols-react-native/animated/book-open-text';
import CircleLetterCIcon from 'xymbols-react-native/animated/circle-letter-c';
import HandshakeIcon from 'xymbols-react-native/animated/handshake';
import ShieldCheckIcon from 'xymbols-react-native/animated/shield-check';
import CircleGaugeIcon from 'xymbols-react-native/animated/circle-gauge';
import QrCodeIcon from 'xymbols-react-native/animated/qr-code';

/** A registry value: an xymbols icon, a spec, a `lazyAnimatedIcon(() => import(...))` entry, or (legacy) a component. */
export type AnimatedIconRegistryValue = AnimatedIconDrawing | LazyAnimatedIconEntry | ComponentType<any>;

/**
 * Animated icons by resolved Lucide name (see animated-icons.md): xymbols' animated icons, with UNA's motions.
 * Native draws them at once; the web registry (animated-icons.web.ts) holds loaders with the same keys instead.
 */
export const animatedIcons: Record<string, AnimatedIconRegistryValue> = {
    House: HouseIcon,
    Compass: CompassIcon,
    TvMinimalPlay: TvMinimalPlayIcon,
    Store: StoreIcon,
    Shapes: ShapesIcon,
    Calendar: CalendarIcon,
    Bell: BellIcon,
    Info: InfoIcon,
    Mail: MailIcon,
    Menu: MenuIcon,
    MessageCircleMore: MessageCircleMoreIcon,
    UsersRound: UsersRoundIcon,
    UserRound: UserRoundIcon,
    File: FileIcon,
    FileText: FileTextIcon,
    MessagesSquare: MessagesSquareIcon,
    SquareCheck: SquareCheckIcon,
    LayoutDashboard: LayoutDashboardIcon,
    Search: SearchIcon,
    Plus: PlusIcon,
    CircleStar: CircleStarIcon,
    Image: ImageIcon,
    Hash: HashIcon,
    BookText: BookTextIcon,
    Briefcase: BriefcaseIcon,
    ShoppingCart: ShoppingCartIcon,
    Building: BuildingIcon,
    Camera: CameraIcon,
    Film: FilmIcon,
    BookOpenText: BookOpenTextIcon,
    CircleLetterC: CircleLetterCIcon,
    Handshake: HandshakeIcon,
    ShieldCheck: ShieldCheckIcon,
    CircleGauge: CircleGaugeIcon,
    QrCode: QrCodeIcon,
};
