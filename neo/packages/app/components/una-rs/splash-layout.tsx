/**
 * The `una_rs_splash` page layout: the page a guest's splash (`./splash.tsx`)
 * is the only block of. The splash is the page's own child, as NEO's splash
 * for UNA draws it (`ui/molecules/sections/splash.tsx`): it takes the height
 * between the header and the footer and centres its content there, on every
 * screen, web and native. una-rs sends a guest nothing else with the splash
 * but the sign-in form, which the splash shows (`lib/una-rs/page.ts`).
 */
import type { ReactNode } from 'react';
import { View } from 'app/design/view';
import { appStatic } from 'app/lib/app-static';
import type { PageElement } from 'app/lib/util/page-data';
import Page from 'app/ui/molecules/page/page';
import RsSplash from './splash';

const SPLASH_SOURCE = 'una-rs:splash';

export default function RsSplashLayout({ children, data }: { children?: ReactNode; data?: any }) {
    const elements = Object.values(data?.elements ?? {}).flat() as PageElement[];
    const splash = elements.find((element) => element?.source === SPLASH_SOURCE)?.content?.[0]?.data;
    return (
        <Page data={data}>
            {/* Without the splash element: the cells, as the default layout's column. */}
            {splash ? <RsSplash data={splash} /> : <View className="w-full sm:p-4">{children}</View>}
            {appStatic('components_footer', {})}
        </Page>
    );
}
