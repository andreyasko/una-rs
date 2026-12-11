package io.unacms.unars

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.MenuBook
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.CalendarToday
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Group
import androidx.compose.material.icons.outlined.Home
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.outlined.LocalFireDepartment
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.Photo
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Shield
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material.icons.outlined.Widgets
import androidx.compose.material.icons.outlined.WorkOutline
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import io.unacms.unacore.UnaIcons

/** Semantic button intent (orthogonal to [UnaControlSurface]). */
enum class UnaButtonVariant {
    SECONDARY,
    PRIMARY,
    GHOST,
    DANGER,
    LINK,
}

/** Control surface axis: [DEFAULT] for in-flow cards/forms, [FLOATING] strictly for overlay chrome. */
enum class UnaControlSurface {
    DEFAULT,
    FLOATING,
}

/**
 * Shared floating Material 3 capsule for overlay chrome (bars, FAB groups, media overlays).
 * Android uses native elevated Material 3 surfaces rather than simulated iOS blur.
 */
@Composable
fun UnaFloatingBar(
    modifier: Modifier = Modifier,
    prominent: Boolean = false,
    content: @Composable RowScope.() -> Unit,
) {
    Surface(
        modifier = modifier,
        shape = CircleShape,
        color = if (prominent) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = if (prominent) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface,
        tonalElevation = 6.dp,
        shadowElevation = 6.dp,
    ) {
        Row(
            modifier = Modifier.padding(UnaMetrics.space1),
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space1),
            verticalAlignment = Alignment.CenterVertically,
            content = content,
        )
    }
}

/** Unified UNA sizing grid for Android Material 3 (48 dp touch-safe floor). */
object UnaMetrics {
    val controlMini = 28.dp
    val controlSmall = 36.dp
    val controlRegular = 44.dp
    val controlLarge = 52.dp
    val controlXLarge = 60.dp
    val minTouchTarget = 48.dp

    val avatarXS = 20.dp
    val avatarSM = 28.dp
    val avatarMD = 36.dp
    val avatarLG = 44.dp
    val avatarXL = 64.dp

    val space1 = 4.dp
    val space2 = 8.dp
    val space3 = 12.dp
    val space4 = 16.dp
    val space6 = 24.dp
    val space8 = 32.dp

    val radiusSmall = 8.dp
    val radiusCard = 14.dp
}

fun unaMaterialIcon(serverIcon: String?): ImageVector = when (UnaIcons.materialKey(serverIcon)) {
    "home" -> Icons.Outlined.Home
    "person" -> Icons.Outlined.Person
    "group" -> Icons.Outlined.Group
    "key" -> Icons.Outlined.Key
    "description" -> Icons.Outlined.Description
    "work" -> Icons.Outlined.WorkOutline
    "menu_book" -> Icons.AutoMirrored.Outlined.MenuBook
    "chat" -> Icons.Outlined.ChatBubbleOutline
    "notifications" -> Icons.Outlined.Notifications
    "search" -> Icons.Outlined.Search
    "settings" -> Icons.Outlined.Settings
    "shield" -> Icons.Outlined.Shield
    "auto_awesome" -> Icons.Outlined.AutoAwesome
    "calendar_today" -> Icons.Outlined.CalendarToday
    "photo" -> Icons.Outlined.Photo
    "add" -> Icons.Outlined.Add
    "check_circle" -> Icons.Outlined.CheckCircle
    "warning" -> Icons.Outlined.Warning
    "local_fire_department" -> Icons.Outlined.LocalFireDepartment
    "layers" -> Icons.Outlined.Layers
    "terminal" -> Icons.Outlined.Terminal
    "lock" -> Icons.Outlined.Lock
    else -> Icons.Outlined.Widgets
}
