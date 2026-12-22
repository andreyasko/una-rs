import { useEffect, useRef, useState, type ReactNode } from 'react';
import { ScrollView, View, useWindowDimensions } from 'react-native';
import { useTranslation } from 'react-i18next';
import { Host, ModalBottomSheet, RNHostView, type ModalBottomSheetRef } from '@expo/ui/jetpack-compose';
import { useBottomSheetData, type BottomSheetData } from 'app/context/bottomsheet';
import { NeoButton } from 'app/design/controls';
import { useNativeTokenColor } from 'app/design/controls/neo-button/native-style-colors';
import { Row } from 'app/design/view';
import { Text } from 'app/design/typography';
import { appSetting } from 'app/lib/util';
import BottomSheetContent from './bottomsheet-content';

type SheetRequest = Exclude<BottomSheetData, false | null>;

const nativeSheets = !!appSetting('theme', 'expo_ui', 'bottom_sheet');
// The sheet stops short of the status bar; what is taller scrolls inside it.
const MAX_FRACTION = 0.9;

/**
 * Android: bottom sheets (`setBottomSheetData`) as a Material 3 modal bottom sheet (Jetpack Compose
 * through Expo UI), the counterpart of the iOS SwiftUI sheet (bottomsheet-native.ios.tsx). The JS
 * sheet (@gorhom/bottom-sheet) stalls partway open on Android, its Reanimated animation stopping
 * until a layout change, so it isn't used here. The request's content is hosted in the sheet, which
 * fits it up to most of the screen. `modal` requests, and `expo_ui.bottom_sheet: false`, open the
 * JS modal (bottomsheet-content.js).
 */
export default function ElementBottomSheetContent() {
    const { bottomSheetData, setBottomSheetData } = useBottomSheetData();
    const sheetRef = useRef<ModalBottomSheetRef>(null);
    // The sheet slides out after the request is cleared; keep drawing what it showed.
    const [shown, setShown] = useState<SheetRequest | null>(null);
    if (bottomSheetData && bottomSheetData !== shown) setShown(bottomSheetData);
    const data = bottomSheetData || shown;
    const container = useNativeTokenColor('bg-popover') as string | undefined;

    // Closed from JS (a row was picked, a form saved): animate out, then unmount.
    useEffect(() => {
        if (bottomSheetData || !shown) return undefined;
        let cancelled = false;
        (sheetRef.current?.hide() ?? Promise.resolve()).finally(() => {
            if (!cancelled) setShown(null);
        });
        return () => {
            cancelled = true;
        };
    }, [bottomSheetData, shown]);

    if (!nativeSheets || data?.modal) return <BottomSheetContent modal />;

    // A swipe down, Back or a tap on the scrim: Compose has already hidden the sheet.
    const onDismissRequest = () => {
        const onClose = shown?.onClose;
        setShown(null);
        setBottomSheetData(null);
        if (typeof onClose === 'function') onClose();
    };

    return (
        // The sheet is a window of its own; its host only needs to be mounted.
        <Host style={{ position: 'absolute', width: 0, height: 0 }}>
            {data ? (
                <ModalBottomSheet ref={sheetRef} onDismissRequest={onDismissRequest} skipPartiallyExpanded containerColor={container}>
                    <RNHostView matchContents={{ vertical: true }}>
                        <SheetBody data={data} onClose={() => setBottomSheetData(null)} />
                    </RNHostView>
                </ModalBottomSheet>
            ) : null}
        </Host>
    );
}

/** A title row with a close button, then the content, scrolling past most of the screen. */
function SheetBody({ data, onClose }: Readonly<{ data: SheetRequest; onClose: () => void }>) {
    const { t } = useTranslation();
    const { height } = useWindowDimensions();
    const { header, content, footer, showClose = true } = data as SheetRequest & { header?: ReactNode; footer?: ReactNode };
    const title = typeof data.title === 'string' ? data.title : null;
    return (
        <View collapsable={false} style={{ maxHeight: height * MAX_FRACTION }}>
            {title || showClose ? (
                <Row className="items-center px-4 pb-1 min-h-11">
                    <Text className="flex-1 text-xl font-bold text-foreground" numberOfLines={1}>{title ?? ''}</Text>
                    {showClose ? (
                        <NeoButton style="bordered" role="close" controlSize="small" borderShape="circle" image="X" accessibilityLabel={t('Close')} onPress={onClose} />
                    ) : null}
                </Row>
            ) : null}
            {header as ReactNode}
            {/* Not `flexGrow`: the sheet takes the content's height, up to the cap above. */}
            <ScrollView style={{ flexGrow: 0 }} keyboardShouldPersistTaps="always" contentContainerStyle={{ paddingHorizontal: 16, paddingBottom: 16 }}>
                {content as ReactNode}
                {footer as ReactNode}
            </ScrollView>
        </View>
    );
}
