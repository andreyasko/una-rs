import { iconStrokeWidth, xymbolsScenes, type AnimatedLucideIconProps } from './animated-lucide-icon.types';

/**
 * Native engine: an xymbols animated icon (`xymbols-react-native/animated/<name>`) drawn with react-native-svg.
 * There is no hover: the motion plays once when the icon becomes active (a tab is chosen), never on mount; the
 * active fill and shapes switch at once, `pressed` scales the icon to 0.96, and Reduce Motion turns the motion
 * off. A `draw` motion plays as a fade here.
 */
export default function AnimatedLucideIcon({
    drawing: Drawing,
    size,
    width,
    height,
    color,
    strokeWidth,
    className: _className,
    active,
    pressed,
    scenes,
    style,
    swapped: _swapped,
    ...rest
}: Readonly<AnimatedLucideIconProps>) {
    return (
        <Drawing
            size={size || 24}
            width={width}
            height={height}
            color={color}
            strokeWidth={iconStrokeWidth(strokeWidth)}
            active={!!active}
            pressed={pressed}
            trigger="active"
            scenes={xymbolsScenes(scenes)}
            style={style}
            {...rest}
        />
    );
}
