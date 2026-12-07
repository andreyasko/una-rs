package io.unacms.unars

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Photo
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Videocam
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.unacms.unacore.MediaView
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

private object UnaImageCache {
    private val cache = LruCache<String, ImageBitmap>(64)

    fun get(url: String): ImageBitmap? = cache.get(url)

    fun put(url: String, bitmap: ImageBitmap) {
        cache.put(url, bitmap)
    }
}

@Composable
fun rememberRemoteImage(url: String?): ImageBitmap? {
    var bitmap by remember(url) { mutableStateOf(url?.let { UnaImageCache.get(it) }) }

    LaunchedEffect(url) {
        if (url.isNullOrEmpty() || bitmap != null) return@LaunchedEffect
        val loaded = withContext(Dispatchers.IO) {
            runCatching {
                val conn = (URL(url).openConnection() as HttpURLConnection).apply {
                    connectTimeout = 8_000
                    readTimeout = 10_000
                    setRequestProperty("Accept", "image/*")
                }
                try {
                    if (conn.responseCode in 200..299) {
                        val bytes = conn.inputStream.use { it.readBytes() }
                        BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
                    } else {
                        null
                    }
                } finally {
                    conn.disconnect()
                }
            }.getOrNull()
        }
        if (loaded != null) {
            UnaImageCache.put(url, loaded)
            bitmap = loaded
        }
    }

    return bitmap
}

/**
 * Renders a remote profile avatar image when available, falling back cleanly to
 * a tinted initials circle on the unified UNA avatar scale.
 */
@Composable
fun UnaAvatarView(
    url: String?,
    fallbackName: String,
    size: Dp = UnaMetrics.avatarMD,
) {
    val initials = fallbackName.replace("@", "").trim().ifEmpty { "U" }.take(2).uppercase()
    val bitmap = rememberRemoteImage(url)
    val textStyle = when {
        size >= UnaMetrics.avatarXL -> MaterialTheme.typography.headlineSmall
        size >= UnaMetrics.avatarLG -> MaterialTheme.typography.titleSmall
        else -> MaterialTheme.typography.labelMedium
    }

    Box(
        modifier = Modifier
            .size(size)
            .clip(CircleShape)
            .background(MaterialTheme.colorScheme.primaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Text(
                text = initials,
                style = textStyle,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onPrimaryContainer,
            )
        }
    }
}

/**
 * Displays image, video, and file attachments on feed cards and chat messages,
 * with tap-to-zoom full-screen lightbox preview for images.
 */
@Composable
fun UnaMediaGalleryView(
    items: List<MediaView>,
    resolveUrl: (String?) -> String?,
    compact: Boolean = false,
) {
    if (items.isEmpty()) return
    var lightboxItem by remember { mutableStateOf<MediaView?>(null) }

    val visualItems = items.filter { it.isImage || it.isVideo }
    val fileItems = items.filter { !it.isImage && !it.isVideo }

    Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
        if (visualItems.size == 1) {
            MediaTile(
                item = visualItems[0],
                imageUrl = resolveUrl(visualItems[0].previewPath),
                height = if (compact) 150.dp else 210.dp,
                modifier = Modifier.fillMaxWidth(),
                onTap = { if (visualItems[0].isImage) lightboxItem = visualItems[0] },
            )
        } else if (visualItems.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                items(visualItems, key = { it.id }) { item ->
                    MediaTile(
                        item = item,
                        imageUrl = resolveUrl(item.previewPath),
                        height = if (compact) 128.dp else 164.dp,
                        modifier = Modifier.width(if (compact) 176.dp else 216.dp),
                        onTap = { if (item.isImage) lightboxItem = item },
                    )
                }
            }
        }

        fileItems.forEach { file ->
            Surface(
                shape = RoundedCornerShape(UnaMetrics.radiusSmall),
                color = MaterialTheme.colorScheme.surfaceVariant,
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(UnaMetrics.space2),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                ) {
                    Icon(Icons.Outlined.Description, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = file.originalName,
                            style = MaterialTheme.typography.bodySmall,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = formatByteSize(file.size),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }

    val active = lightboxItem
    if (active != null) {
        MediaLightboxDialog(
            item = active,
            imageUrl = resolveUrl(active.fullPath),
            onDismiss = { lightboxItem = null },
        )
    }
}

@Composable
private fun MediaTile(
    item: MediaView,
    imageUrl: String?,
    height: Dp,
    modifier: Modifier = Modifier,
    onTap: () -> Unit,
) {
    val bitmap = rememberRemoteImage(imageUrl)
    Box(
        modifier = modifier
            .height(height)
            .clip(RoundedCornerShape(UnaMetrics.radiusSmall))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .clickable(onClick = onTap),
        contentAlignment = Alignment.Center,
    ) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = item.originalName,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Icon(
                imageVector = if (item.isVideo) Icons.Outlined.Videocam else Icons.Outlined.Photo,
                contentDescription = item.originalName,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(32.dp),
            )
        }

        if (item.isVideo) {
            val ms = item.durationMs
            val label = if (ms != null && ms > 0) {
                val secs = ms / 1000
                "%d:%02d".format(secs / 60, secs % 60)
            } else {
                "Video"
            }
            Surface(
                color = Color.Black.copy(alpha = 0.68f),
                shape = RoundedCornerShape(50),
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(UnaMetrics.space2),
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Icon(Icons.Outlined.PlayArrow, contentDescription = null, tint = Color.White, modifier = Modifier.size(14.dp))
                    Text(label, style = MaterialTheme.typography.labelSmall, color = Color.White)
                }
            }
        }
    }
}

@Composable
private fun MediaLightboxDialog(
    item: MediaView,
    imageUrl: String?,
    onDismiss: () -> Unit,
) {
    val bitmap = rememberRemoteImage(imageUrl)
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color.Black),
        ) {
            if (bitmap != null) {
                Image(
                    bitmap = bitmap,
                    contentDescription = item.originalName,
                    contentScale = ContentScale.Fit,
                    modifier = Modifier.fillMaxSize(),
                )
            } else {
                Column(
                    modifier = Modifier.align(Alignment.Center),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Icon(Icons.Outlined.Photo, contentDescription = null, tint = Color.White, modifier = Modifier.size(48.dp))
                    Spacer(Modifier.height(UnaMetrics.space2))
                    Text(item.originalName, color = Color.White, style = MaterialTheme.typography.bodyMedium)
                }
            }

            IconButton(
                onClick = onDismiss,
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(UnaMetrics.space4),
            ) {
                Icon(Icons.Outlined.Close, contentDescription = "Close preview", tint = Color.White)
            }
        }
    }
}

private fun formatByteSize(bytes: Long): String = when {
    bytes >= 1_048_576L -> "%.1f MB".format(bytes / 1_048_576.0)
    bytes >= 1_024L -> "%d KB".format(bytes / 1_024L)
    else -> "$bytes B"
}
