/**
 * One row of cards people scroll sideways: the showcases on Explore, UNA's
 * `browse_simple` blocks with `view: row` (elements/browse-simple.tsx) and
 * una-rs lists with `view: row` (components/una-rs/list-block.tsx).
 *
 * Web: a row that scrolls on its own, each card as wide as its list's
 * `layout` class makes it. Native has no overflow scrolling and those
 * widths are fractions of a row that has no width of its own there, so
 * cards sit in a horizontal scroll view, most of the screen wide.
 */
import { Children, isValidElement, type ReactNode } from 'react';
import { Platform, useWindowDimensions } from 'react-native';
import { Row, ScrollView, View } from 'app/design/view';

/** A card's width on native: most of the screen, so the next one peeks in. */
const NATIVE_SHARE = 0.8;
const NATIVE_MAX = 360;

export default function ShowcaseRow({ layout, children }: { layout: string; children: ReactNode }) {
    const { width } = useWindowDimensions();
    const items = Children.toArray(children).filter(isValidElement);
    if (Platform.OS === 'web') {
        return (
            <Row className="@container/list -mx-2 -my-2 overflow-x-scroll">
                {items.map((item) => (
                    <View key={item.key} className={layout || 'w-full'}>
                        {item}
                    </View>
                ))}
            </Row>
        );
    }
    const cardWidth = Math.min(Math.round(width * NATIVE_SHARE), NATIVE_MAX);
    return (
        <ScrollView horizontal showsHorizontalScrollIndicator={false} className="-mx-1" contentContainerClassName="px-1 py-1 gap-3">
            {items.map((item) => (
                <View key={item.key} style={{ width: cardWidth }}>
                    {item}
                </View>
            ))}
        </ScrollView>
    );
}
