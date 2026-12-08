package io.unacms.unars

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.outlined.CalendarToday
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.LocationOn
import androidx.compose.material.icons.outlined.People
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.unacms.unacore.CommentView
import io.unacms.unacore.DiscussionView
import io.unacms.unacore.EventView
import io.unacms.unacore.GroupView
import io.unacms.unacore.KnownEventRsvpStatus
import io.unacms.unacore.KnownMemberStatus
import io.unacms.unacore.OpenEnum
import kotlinx.coroutines.launch

@Composable
fun GroupRowCard(group: GroupView, session: AppSessionState) {
    var isActing by remember(group.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    UnaCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            UnaAvatarView(url = null, fallbackName = group.displayName, size = UnaMetrics.avatarLG)
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    group.displayName,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    "${group.memberCount} ${session.t("groups.members")} · ${group.visibility.rawValue.replaceFirstChar { it.uppercase() }}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (session.currentUser != null) {
                val status = group.viewer?.status
                val label = when (status) {
                    OpenEnum.Known(KnownMemberStatus.Active) -> session.t("groups.leave")
                    OpenEnum.Known(KnownMemberStatus.Pending) -> session.t("groups.requested")
                    else -> session.t("groups.join")
                }
                OutlinedButton(
                    enabled = !isActing,
                    onClick = {
                        scope.launch {
                            isActing = true
                            runCatching { session.toggleGroupMembership(group) }
                            isActing = false
                        }
                    },
                    modifier = Modifier.heightIn(min = UnaMetrics.controlSmall),
                ) {
                    Text(label, style = MaterialTheme.typography.labelMedium)
                }
            }
        }
        if (group.about.isNotEmpty()) {
            Spacer(Modifier.height(UnaMetrics.space2))
            Text(
                group.about,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
fun EventRowCard(event: EventView, session: AppSessionState) {
    var isActing by remember(event.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    UnaCard {
        event.cover?.let { cover ->
            UnaMediaGalleryView(items = listOf(cover), resolveUrl = { session.resolveUrl(it) }, compact = true)
            Spacer(Modifier.height(UnaMetrics.space2))
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Icon(Icons.Outlined.CalendarToday, contentDescription = null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.primary)
                Text(
                    event.startsAt.take(16).replace("T", " "),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Icon(Icons.Outlined.People, contentDescription = null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("${event.goingCount}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Spacer(Modifier.height(UnaMetrics.space2))
        Text(event.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        if (event.summary.isNotEmpty()) {
            Spacer(Modifier.height(UnaMetrics.space1))
            Text(
                event.summary,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        event.location?.takeIf { it.isNotEmpty() }?.let { loc ->
            Spacer(Modifier.height(UnaMetrics.space1))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Icon(Icons.Outlined.LocationOn, contentDescription = null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(loc, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (session.currentUser != null) {
            val currentRsvp = event.viewer?.rsvp
            val isGoing = currentRsvp == OpenEnum.Known(KnownEventRsvpStatus.Going)
            val isMaybe = currentRsvp == OpenEnum.Known(KnownEventRsvpStatus.Maybe)
            Spacer(Modifier.height(UnaMetrics.space3))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
            ) {
                if (isGoing) {
                    Button(
                        enabled = !isActing,
                        onClick = {
                            scope.launch {
                                isActing = true
                                runCatching { session.setEventRsvp(event, null) }
                                isActing = false
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.controlSmall),
                    ) {
                        Icon(Icons.Outlined.CheckCircle, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text(session.t("events.going"))
                    }
                } else {
                    OutlinedButton(
                        enabled = !isActing,
                        onClick = {
                            scope.launch {
                                isActing = true
                                runCatching { session.setEventRsvp(event, OpenEnum.Known(KnownEventRsvpStatus.Going)) }
                                isActing = false
                            }
                        },
                        modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.controlSmall),
                    ) {
                        Text(session.t("events.going"))
                    }
                }

                OutlinedButton(
                    enabled = !isActing,
                    onClick = {
                        scope.launch {
                            isActing = true
                            val next = if (isMaybe) null else OpenEnum.Known(KnownEventRsvpStatus.Maybe)
                            runCatching { session.setEventRsvp(event, next) }
                            isActing = false
                        }
                    },
                    modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.controlSmall),
                ) {
                    Text(if (isMaybe) session.t("events.cancel_rsvp") else session.t("events.maybe"))
                }
            }
        }
    }
}

@Composable
fun DiscussionRowCard(
    discussion: DiscussionView,
    session: AppSessionState,
    onOpen: () -> Unit,
) {
    UnaCard(modifier = Modifier.clickable(onClick = onOpen)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space1)) {
                if (discussion.pinned) {
                    Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = RoundedCornerShape(50)) {
                        Text(
                            session.t("discussions.pinned"),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onPrimaryContainer,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                        )
                    }
                }
                if (discussion.resolved) {
                    Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = RoundedCornerShape(50)) {
                        Text(
                            session.t("discussions.resolved"),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                        )
                    }
                }
            }
            Text(
                "${discussion.stats.replies} ${session.t("discussions.replies")}",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.height(UnaMetrics.space2))
        Text(discussion.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        if (discussion.excerpt.isNotEmpty()) {
            Spacer(Modifier.height(UnaMetrics.space1))
            Text(
                discussion.excerpt,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.height(UnaMetrics.space2))
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            discussion.author?.let { author ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                    UnaAvatarView(url = session.resolveUrl(author.avatar), fallbackName = author.displayName, size = UnaMetrics.avatarSM)
                    Text(author.displayName, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            Text(discussion.lastActivityAt.take(10), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
fun NewDiscussionDialog(session: AppSessionState, onDismiss: () -> Unit) {
    var title by remember { mutableStateOf("") }
    var body by remember { mutableStateOf("") }
    var isPublishing by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(session.t("discussions.new")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                OutlinedTextField(
                    value = title,
                    onValueChange = { title = it },
                    label = { Text("Title") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = body,
                    onValueChange = { body = it },
                    label = { Text("Details") },
                    minLines = 3,
                    maxLines = 6,
                    modifier = Modifier.fillMaxWidth(),
                )
                errorMessage?.let { err ->
                    Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            Button(
                enabled = title.trim().isNotEmpty() && body.trim().isNotEmpty() && !isPublishing,
                onClick = {
                    scope.launch {
                        isPublishing = true
                        errorMessage = null
                        try {
                            session.createDiscussion(title.trim(), body.trim())
                            onDismiss()
                        } catch (e: Exception) {
                            errorMessage = e.message ?: "Failed to publish discussion."
                        } finally {
                            isPublishing = false
                        }
                    }
                },
            ) {
                Text("Publish")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DiscussionRepliesSheet(
    discussion: DiscussionView,
    session: AppSessionState,
    onDismiss: () -> Unit,
) {
    var replies by remember(discussion.id) { mutableStateOf<List<CommentView>>(emptyList()) }
    var draft by remember(discussion.id) { mutableStateOf("") }
    var isLoading by remember(discussion.id) { mutableStateOf(true) }
    var isSending by remember(discussion.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(discussion.id) {
        isLoading = true
        replies = runCatching { session.fetchComments(discussion.id) }.getOrDefault(emptyList())
        isLoading = false
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = UnaMetrics.space4)
                .padding(bottom = UnaMetrics.space4),
        ) {
            Text(discussion.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            if (discussion.excerpt.isNotEmpty()) {
                Spacer(Modifier.height(UnaMetrics.space1))
                Text(discussion.excerpt, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Spacer(Modifier.height(UnaMetrics.space3))
            HorizontalDivider()
            LazyColumn(
                modifier = Modifier.fillMaxWidth().heightIn(min = 160.dp, max = 380.dp),
                contentPadding = PaddingValues(vertical = UnaMetrics.space3),
                verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
            ) {
                if (isLoading && replies.isEmpty()) {
                    item {
                        Box(modifier = Modifier.fillMaxWidth().padding(UnaMetrics.space4), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator()
                        }
                    }
                } else if (replies.isEmpty()) {
                    item {
                        Text("No replies yet.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                } else {
                    items(replies, key = { it.id }) { reply ->
                        UnaCard {
                            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(reply.author?.displayName ?: "Member", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
                                Text(reply.createdAt.take(10), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Spacer(Modifier.height(UnaMetrics.space1))
                            Text(reply.body, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }
            if (session.currentUser != null && !discussion.locked) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                ) {
                    OutlinedTextField(
                        value = draft,
                        onValueChange = { draft = it },
                        placeholder = { Text("Write a reply…") },
                        maxLines = 3,
                        modifier = Modifier.weight(1f),
                    )
                    IconButton(
                        enabled = draft.trim().isNotEmpty() && !isSending,
                        onClick = {
                            val text = draft.trim()
                            scope.launch {
                                isSending = true
                                runCatching {
                                    val created = session.postComment(discussion.id, text)
                                    replies = replies + created
                                    draft = ""
                                }
                                isSending = false
                            }
                        },
                        modifier = Modifier.size(UnaMetrics.minTouchTarget),
                    ) {
                        Icon(Icons.AutoMirrored.Outlined.Send, contentDescription = "Send reply")
                    }
                }
            }
        }
    }
}

@Composable
fun EditProfileDialog(session: AppSessionState, onDismiss: () -> Unit) {
    val active = session.currentUser?.activeProfile
    var displayName by remember { mutableStateOf(active?.displayName.orEmpty()) }
    var handle by remember { mutableStateOf(active?.handle.orEmpty()) }
    var about by remember { mutableStateOf("") }
    var isSaving by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(active?.id) {
        val id = active?.id ?: return@LaunchedEffect
        runCatching { session.fetchProfile(id) }.getOrNull()?.let { full ->
            about = full.about.orEmpty()
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(session.t("profile.edit")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                OutlinedTextField(
                    value = displayName,
                    onValueChange = { displayName = it },
                    label = { Text(session.t("profile.display_name")) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = handle,
                    onValueChange = { handle = it },
                    label = { Text(session.t("profile.handle")) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = about,
                    onValueChange = { about = it },
                    label = { Text(session.t("profile.about")) },
                    minLines = 3,
                    maxLines = 5,
                    modifier = Modifier.fillMaxWidth(),
                )
                errorMessage?.let { err ->
                    Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            Button(
                enabled = displayName.trim().isNotEmpty() && !isSaving,
                onClick = {
                    scope.launch {
                        isSaving = true
                        errorMessage = null
                        try {
                            session.updateActiveProfile(displayName, handle, about)
                            onDismiss()
                        } catch (e: Exception) {
                            errorMessage = e.message ?: "Unable to update profile."
                        } finally {
                            isSaving = false
                        }
                    }
                },
            ) {
                Text(session.t("profile.save"))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}
