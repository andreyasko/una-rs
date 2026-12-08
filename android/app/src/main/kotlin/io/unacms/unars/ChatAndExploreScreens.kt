package io.unacms.unars

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.PersonAdd
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.unacms.unacore.ChatMessageView
import io.unacms.unacore.ClientTypeInfo
import io.unacms.unacore.ConversationView
import io.unacms.unacore.DiscussionView
import io.unacms.unacore.MediaView
import io.unacms.unacore.ProfileConnections
import io.unacms.unacore.ProfileSummary
import io.unacms.unacore.SearchContentHit
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun ChatInboxScreen(
    session: AppSessionState,
    onOpenConversation: (ConversationView) -> Unit,
    onGoHome: () -> Unit,
    onStartNewChat: () -> Unit,
) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
    ) {
        if (session.currentUser == null) {
            item {
                UnaCard {
                    Text("Sign in to message", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.height(UnaMetrics.space2))
                    Text(
                        "Sign in on the Home tab to send and receive direct messages in real time.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(Modifier.height(UnaMetrics.space3))
                    Button(
                        onClick = onGoHome,
                        modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text("Go to Home")
                    }
                }
            }
        } else if (session.conversations.isEmpty() && !session.isLoading) {
            item {
                UnaCard {
                    Text("No conversations yet", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.height(UnaMetrics.space2))
                    Text(
                        "Start a direct conversation with anyone in your community.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(Modifier.height(UnaMetrics.space3))
                    Button(
                        onClick = onStartNewChat,
                        modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text("New Message")
                    }
                }
            }
        } else {
            val viewerProfileId = session.currentUser?.activeProfile?.id
            items(session.conversations, key = { it.id }) { convo ->
                ConversationRowCard(
                    conversation = convo,
                    viewerProfileId = viewerProfileId,
                    resolveUrl = { session.resolveUrl(it) },
                    onClick = { onOpenConversation(convo) },
                )
            }
        }
    }
}

@Composable
private fun ConversationRowCard(
    conversation: ConversationView,
    viewerProfileId: String?,
    resolveUrl: (String?) -> String?,
    onClick: () -> Unit,
) {
    val title = conversation.displayTitle(viewerProfileId)
    val peerAvatar = conversation.members.firstOrNull { it.id != viewerProfileId }?.avatar
        ?: conversation.members.firstOrNull()?.avatar
    val preview = when {
        conversation.lastMessage == null -> "No messages yet"
        conversation.lastMessage?.deleted == true -> "Message deleted"
        conversation.lastMessage?.text.isNullOrEmpty() -> "New message"
        else -> conversation.lastMessage?.text.orEmpty()
    }

    UnaCard(modifier = Modifier.clickable(onClick = onClick)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            UnaAvatarView(url = resolveUrl(peerAvatar), fallbackName = title, size = UnaMetrics.avatarLG)
            Column(modifier = Modifier.weight(1f)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = title,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(UnaMetrics.space2))
                    Text(
                        text = conversation.updatedAt.take(10),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Spacer(Modifier.height(2.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = preview,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (conversation.unread > 0) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                        fontWeight = if (conversation.unread > 0) FontWeight.Medium else FontWeight.Normal,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (conversation.unread > 0) {
                        Spacer(Modifier.width(UnaMetrics.space2))
                        Badge { Text("${conversation.unread}") }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatThreadScreen(
    conversation: ConversationView,
    session: AppSessionState,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val viewerProfileId = session.currentUser?.activeProfile?.id
    var messages by remember(conversation.id) { mutableStateOf<List<ChatMessageView>>(emptyList()) }
    var draft by remember(conversation.id) { mutableStateOf("") }
    var pendingMedia by remember(conversation.id) { mutableStateOf<List<MediaView>>(emptyList()) }
    var isUploading by remember(conversation.id) { mutableStateOf(false) }
    var isLoading by remember(conversation.id) { mutableStateOf(true) }
    var isSending by remember(conversation.id) { mutableStateOf(false) }
    var errorMessage by remember(conversation.id) { mutableStateOf<String?>(null) }
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()

    val mediaPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            isUploading = true
            errorMessage = null
            try {
                val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                    ?: error("Unable to read selected image.")
                val mime = context.contentResolver.getType(uri) ?: "image/jpeg"
                val ext = if (mime.contains("png")) "png" else "jpg"
                val uploaded = session.uploadMedia(bytes, "chat-photo.$ext", mime)
                pendingMedia = pendingMedia + uploaded
            } catch (e: Exception) {
                errorMessage = "Upload failed: ${e.message ?: "error"}"
            } finally {
                isUploading = false
            }
        }
    }

    val orderedMessages = remember(messages) {
        messages.sortedWith(compareBy<ChatMessageView> { it.createdAt }.thenBy { it.id })
    }

    suspend fun reloadMessages() {
        isLoading = true
        errorMessage = null
        try {
            val loaded = session.fetchMessages(conversation.id)
            messages = loaded
            val newest = loaded.sortedWith(compareBy<ChatMessageView> { it.createdAt }.thenBy { it.id }).lastOrNull()
            if (newest != null) {
                session.markConversationRead(conversation.id, newest.id)
            }
        } catch (e: Exception) {
            errorMessage = e.message ?: "Unable to load messages."
        } finally {
            isLoading = false
        }
    }

    LaunchedEffect(conversation.id) {
        reloadMessages()
    }

    LaunchedEffect(session.messageEventTick) {
        if (session.messageEventTick > 0 &&
            (session.lastMessageEventConversationId == null || session.lastMessageEventConversationId == conversation.id)
        ) {
            reloadMessages()
        }
    }

    LaunchedEffect(orderedMessages.size) {
        if (orderedMessages.isNotEmpty()) {
            listState.animateScrollToItem(orderedMessages.lastIndex)
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        conversation.displayTitle(viewerProfileId),
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = "Back")
                    }
                },
            )
        },
        bottomBar = {
            Surface(tonalElevation = 2.dp) {
                Column {
                    HorizontalDivider()
                    if (pendingMedia.isNotEmpty()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = UnaMetrics.space4, vertical = UnaMetrics.space1),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                "${pendingMedia.size} attachment(s) ready",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.primary,
                            )
                            TextButton(onClick = { pendingMedia = emptyList() }) {
                                Text("Clear")
                            }
                        }
                    }
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = UnaMetrics.space3, vertical = UnaMetrics.space2),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                    ) {
                        if (session.config.features.uploadsEnabled) {
                            IconButton(
                                enabled = !isUploading,
                                onClick = {
                                    mediaPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                                },
                                modifier = Modifier.size(UnaMetrics.minTouchTarget),
                            ) {
                                Icon(Icons.Outlined.PhotoLibrary, contentDescription = "Attach photo")
                            }
                        }
                        OutlinedTextField(
                            value = draft,
                            onValueChange = { draft = it },
                            placeholder = { Text("Message…") },
                            maxLines = 4,
                            modifier = Modifier.weight(1f),
                        )
                        IconButton(
                            enabled = (draft.trim().isNotEmpty() || pendingMedia.isNotEmpty()) && !isSending && !isUploading,
                            onClick = {
                                val text = draft.trim()
                                val mediaIds = pendingMedia.map { it.id }
                                scope.launch {
                                    isSending = true
                                    errorMessage = null
                                    try {
                                        val sent = session.sendMessage(conversation.id, text, mediaIds)
                                        messages = messages + sent
                                        draft = ""
                                        pendingMedia = emptyList()
                                    } catch (e: Exception) {
                                        errorMessage = "Queued offline or failed: ${e.message ?: "error"}"
                                    } finally {
                                        isSending = false
                                    }
                                }
                            },
                            modifier = Modifier.size(UnaMetrics.minTouchTarget),
                        ) {
                            Icon(Icons.AutoMirrored.Outlined.Send, contentDescription = "Send message")
                        }
                    }
                }
            }
        },
    ) { padding ->
        LazyColumn(
            state = listState,
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
            contentPadding = PaddingValues(UnaMetrics.space4),
            verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
        ) {
            errorMessage?.let { err ->
                item {
                    UnaCard {
                        Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            }
            if (isLoading && orderedMessages.isEmpty()) {
                item {
                    Box(modifier = Modifier.fillMaxWidth().padding(UnaMetrics.space6), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator()
                    }
                }
            } else if (orderedMessages.isEmpty()) {
                item {
                    UnaCard {
                        Text("Say hello", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Spacer(Modifier.height(UnaMetrics.space1))
                        Text(
                            "Messages in this conversation sync live over WebSocket.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            } else {
                items(orderedMessages, key = { it.id }) { msg ->
                    val isMine = msg.author?.id == viewerProfileId
                    MessageBubbleRow(
                        message = msg,
                        isMine = isMine,
                        resolveUrl = { session.resolveUrl(it) },
                    )
                }
            }
        }
    }
}

@Composable
private fun MessageBubbleRow(
    message: ChatMessageView,
    isMine: Boolean,
    resolveUrl: (String?) -> String?,
) {
    val shortTime = if (message.createdAt.length >= 16) {
        message.createdAt.substring(11, 16)
    } else {
        message.createdAt.take(10)
    }

    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = if (isMine) Arrangement.End else Arrangement.Start,
    ) {
        Column(
            horizontalAlignment = if (isMine) Alignment.End else Alignment.Start,
            modifier = Modifier.widthIn(max = 290.dp),
        ) {
            val sender = message.author
            if (!isMine && sender != null) {
                Text(
                    text = sender.displayName,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
                )
            }
            if (!message.deleted && message.media.isNotEmpty()) {
                UnaMediaGalleryView(items = message.media, resolveUrl = resolveUrl, compact = true)
                Spacer(Modifier.height(4.dp))
            }
            if (message.deleted || message.text.isNotEmpty()) {
                Surface(
                    shape = RoundedCornerShape(UnaMetrics.radiusCard),
                    color = if (isMine) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant,
                ) {
                    Text(
                        text = if (message.deleted) "Message deleted" else message.text,
                        style = MaterialTheme.typography.bodyMedium,
                        fontStyle = if (message.deleted) FontStyle.Italic else FontStyle.Normal,
                        color = if (isMine) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = UnaMetrics.space3, vertical = UnaMetrics.space2),
                    )
                }
            }
            Text(
                text = shortTime,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
            )
        }
    }
}

@Composable
fun NewChatPickerDialog(
    session: AppSessionState,
    onDismiss: () -> Unit,
    onStarted: (ConversationView) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    var searchResults by remember { mutableStateOf<List<ProfileSummary>>(emptyList()) }
    var isStarting by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(query) {
        val trimmed = query.trim()
        if (trimmed.isEmpty()) {
            searchResults = emptyList()
            return@LaunchedEffect
        }
        delay(200)
        searchResults = runCatching { session.searchPeople(trimmed) }.getOrDefault(emptyList())
    }

    val myId = session.currentUser?.activeProfile?.id
    val people = (if (query.trim().isEmpty()) session.people else searchResults).filter { it.id != myId }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New Message") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("Search people…") },
                    singleLine = true,
                    leadingIcon = { Icon(Icons.Outlined.Search, contentDescription = null) },
                    modifier = Modifier.fillMaxWidth(),
                )
                errorMessage?.let { err ->
                    Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
                if (people.isEmpty()) {
                    Text("No members found.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    LazyColumn(
                        modifier = Modifier.heightIn(max = 260.dp),
                        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                    ) {
                        items(people, key = { it.id }) { person ->
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(UnaMetrics.radiusSmall))
                                    .clickable(enabled = !isStarting) {
                                        scope.launch {
                                            isStarting = true
                                            errorMessage = null
                                            try {
                                                val convo = session.startDirectChat(person.id)
                                                onDismiss()
                                                onStarted(convo)
                                            } catch (e: Exception) {
                                                errorMessage = e.message ?: "Failed to start conversation."
                                            } finally {
                                                isStarting = false
                                            }
                                        }
                                    }
                                    .padding(vertical = UnaMetrics.space2, horizontal = UnaMetrics.space1),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(UnaMetrics.avatarMD)
                                        .clip(CircleShape)
                                        .background(MaterialTheme.colorScheme.primaryContainer),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Text(
                                        person.displayName.take(2).uppercase(),
                                        style = MaterialTheme.typography.labelMedium,
                                        color = MaterialTheme.colorScheme.onPrimaryContainer,
                                    )
                                }
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(person.displayName, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                                    person.handle?.takeIf { it.isNotEmpty() }?.let { handle ->
                                        Text("@$handle", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                                Icon(Icons.Outlined.ChatBubbleOutline, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {},
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

private enum class ExploreFilter(val labelKey: String) {
    All("explore.all"),
    Groups("explore.groups"),
    Events("explore.events"),
    Discussions("explore.discussions"),
    People("explore.people"),
}

@Composable
fun ExploreScreen(
    session: AppSessionState,
    onOpenType: (ClientTypeInfo) -> Unit,
    onOpenProfile: (String) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    var selectedFilter by remember { mutableStateOf(ExploreFilter.All) }
    var peopleResults by remember { mutableStateOf<List<ProfileSummary>>(emptyList()) }
    var contentResults by remember { mutableStateOf<List<SearchContentHit>>(emptyList()) }
    var isSearching by remember { mutableStateOf(false) }
    var searchError by remember { mutableStateOf<String?>(null) }
    var showNewDiscussion by remember { mutableStateOf(false) }
    var selectedDiscussion by remember { mutableStateOf<DiscussionView?>(null) }

    LaunchedEffect(session.deepLinkedSearchQuery) {
        val incoming = session.deepLinkedSearchQuery
        if (!incoming.isNullOrEmpty()) {
            query = incoming
            session.deepLinkedSearchQuery = null
        }
    }

    val trimmedQuery = query.trim()

    LaunchedEffect(trimmedQuery) {
        if (trimmedQuery.isEmpty()) {
            peopleResults = emptyList()
            contentResults = emptyList()
            searchError = null
            isSearching = false
            return@LaunchedEffect
        }
        delay(220)
        isSearching = true
        searchError = null
        try {
            peopleResults = session.searchPeople(trimmedQuery)
            contentResults = session.searchContent(trimmedQuery)
        } catch (e: Exception) {
            searchError = e.message ?: "Search failed."
        } finally {
            isSearching = false
        }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
    ) {
        item {
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text(session.t("explore.search_placeholder")) },
                singleLine = true,
                leadingIcon = { Icon(Icons.Outlined.Search, contentDescription = null) },
                trailingIcon = {
                    if (query.isNotEmpty()) {
                        IconButton(onClick = { query = "" }) {
                            Icon(Icons.Outlined.Close, contentDescription = "Clear search")
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            )
        }

        if (trimmedQuery.isNotEmpty()) {
            if (isSearching && peopleResults.isEmpty() && contentResults.isEmpty()) {
                item {
                    Box(modifier = Modifier.fillMaxWidth().padding(UnaMetrics.space6), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator()
                    }
                }
            } else if (searchError != null) {
                item {
                    UnaCard {
                        Text(searchError.orEmpty(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            } else if (peopleResults.isEmpty() && contentResults.isEmpty()) {
                item {
                    UnaCard {
                        Text("No results for \"$trimmedQuery\"", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Spacer(Modifier.height(UnaMetrics.space1))
                        Text("Try another name, handle, or keyword.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            } else {
                if (peopleResults.isNotEmpty()) {
                    item {
                        Text("People (${peopleResults.size})", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    }
                    items(peopleResults, key = { "sp-${it.id}" }) { person ->
                        ProfileDirectoryCard(
                            person = person,
                            avatarUrl = session.resolveUrl(person.avatar),
                            onClick = { onOpenProfile(person.id) },
                        )
                    }
                }
                if (contentResults.isNotEmpty()) {
                    item {
                        Text("Content (${contentResults.size})", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    }
                    items(contentResults, key = { "sc-${it.id}" }) { hit ->
                        SearchContentCardRow(hit = hit, onOpenAuthor = onOpenProfile)
                    }
                }
            }
        } else {
            item {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                    items(ExploreFilter.entries) { filter ->
                        FilterChip(
                            selected = selectedFilter == filter,
                            onClick = { selectedFilter = filter },
                            label = { Text(session.t(filter.labelKey)) },
                        )
                    }
                }
            }

            if (selectedFilter == ExploreFilter.All) {
                item {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(session.t("explore.spaces_types"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        if (session.config.types.isNotEmpty()) {
                            Text(
                                "${session.config.types.size}",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }

                if (session.config.types.isEmpty()) {
                    item {
                        UnaCard {
                            Text(
                                "Publish a custom type or install an App Pack in Studio, then refresh.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                } else {
                    items(session.config.types, key = { "t-${it.typeKey}" }) { typeInfo ->
                        UnaCard(modifier = Modifier.clickable { onOpenType(typeInfo) }) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(UnaMetrics.avatarLG)
                                        .clip(RoundedCornerShape(UnaMetrics.radiusSmall))
                                        .background(MaterialTheme.colorScheme.primaryContainer),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Icon(
                                        imageVector = unaMaterialIcon(typeInfo.icon),
                                        contentDescription = null,
                                        tint = MaterialTheme.colorScheme.onPrimaryContainer,
                                    )
                                }
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(typeInfo.localizedPlural(), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                                    Text(
                                        "${typeInfo.typeKey} · v${typeInfo.version} · ${typeInfo.fieldCount} fields",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            }

            if (selectedFilter == ExploreFilter.All || selectedFilter == ExploreFilter.Groups) {
                val visibleGroups = if (selectedFilter == ExploreFilter.All) session.groups.take(4) else session.groups
                if (visibleGroups.isNotEmpty() || selectedFilter == ExploreFilter.Groups) {
                    item {
                        Text(session.t("explore.groups"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    }
                    if (visibleGroups.isEmpty()) {
                        item {
                            UnaCard { Text(session.t("groups.empty"), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                    } else {
                        items(visibleGroups, key = { "g-${it.id}" }) { group ->
                            GroupRowCard(group = group, session = session)
                        }
                    }
                }
            }

            if (selectedFilter == ExploreFilter.All || selectedFilter == ExploreFilter.Events) {
                val visibleEvents = if (selectedFilter == ExploreFilter.All) session.events.take(4) else session.events
                if (visibleEvents.isNotEmpty() || selectedFilter == ExploreFilter.Events) {
                    item {
                        Text(session.t("explore.events"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    }
                    if (visibleEvents.isEmpty()) {
                        item {
                            UnaCard { Text(session.t("events.empty"), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                    } else {
                        items(visibleEvents, key = { "e-${it.id}" }) { event ->
                            EventRowCard(event = event, session = session)
                        }
                    }
                }
            }

            if (selectedFilter == ExploreFilter.All || selectedFilter == ExploreFilter.Discussions) {
                val visibleDiscussions = if (selectedFilter == ExploreFilter.All) session.discussions.take(4) else session.discussions
                if (visibleDiscussions.isNotEmpty() || selectedFilter == ExploreFilter.Discussions) {
                    item {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(session.t("explore.discussions"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                            if (session.currentUser != null) {
                                TextButton(onClick = { showNewDiscussion = true }) {
                                    Text(session.t("discussions.new"))
                                }
                            }
                        }
                    }
                    if (visibleDiscussions.isEmpty()) {
                        item {
                            UnaCard { Text(session.t("discussions.empty"), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                    } else {
                        items(visibleDiscussions, key = { "d-${it.id}" }) { disc ->
                            DiscussionRowCard(discussion = disc, session = session, onOpen = { selectedDiscussion = disc })
                        }
                    }
                }
            }

            if (selectedFilter == ExploreFilter.All || selectedFilter == ExploreFilter.People) {
                item {
                    Spacer(Modifier.height(UnaMetrics.space1))
                    Text(session.t("explore.people"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                }

                if (session.people.isEmpty()) {
                    item {
                        UnaCard {
                            Text(
                                "Tap Refresh to discover community members.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                } else {
                    items(session.people, key = { "p-${it.id}" }) { person ->
                        ProfileDirectoryCard(
                            person = person,
                            avatarUrl = session.resolveUrl(person.avatar),
                            onClick = { onOpenProfile(person.id) },
                        )
                    }
                }
            }
        }
    }

    if (showNewDiscussion) {
        NewDiscussionDialog(session = session, onDismiss = { showNewDiscussion = false })
    }

    val activeDiscussion = selectedDiscussion
    if (activeDiscussion != null) {
        DiscussionRepliesSheet(
            discussion = activeDiscussion,
            session = session,
            onDismiss = { selectedDiscussion = null },
        )
    }
}

@Composable
private fun ProfileDirectoryCard(person: ProfileSummary, avatarUrl: String? = null, onClick: () -> Unit) {
    UnaCard(modifier = Modifier.clickable(onClick = onClick)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            UnaAvatarView(url = avatarUrl, fallbackName = person.displayName, size = UnaMetrics.avatarMD)
            Column(modifier = Modifier.weight(1f)) {
                Text(person.displayName, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                person.handle?.takeIf { it.isNotEmpty() }?.let { handle ->
                    Text("@$handle", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                person.about?.takeIf { it.isNotEmpty() }?.let { about ->
                    Text(
                        about,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Icon(Icons.Outlined.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun SearchContentCardRow(hit: SearchContentHit, onOpenAuthor: (String) -> Unit) {
    UnaCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Surface(
                color = MaterialTheme.colorScheme.secondaryContainer,
                shape = RoundedCornerShape(50),
            ) {
                Text(
                    text = hit.kind.replace('_', ' ').replaceFirstChar { it.uppercase() },
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSecondaryContainer,
                    modifier = Modifier.padding(horizontal = UnaMetrics.space2, vertical = 2.dp),
                )
            }
            hit.publishedAt?.let { published ->
                Text(published.take(10), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Spacer(Modifier.height(UnaMetrics.space2))
        Text(hit.displayTitle, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        val body = hit.card?.text
        if (!body.isNullOrEmpty() && body != hit.displayTitle) {
            Spacer(Modifier.height(UnaMetrics.space1))
            Text(
                body,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
        }
        hit.author?.let { author ->
            Spacer(Modifier.height(UnaMetrics.space2))
            Text(
                text = "By ${author.displayName}",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.clickable { onOpenAuthor(author.id) },
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProfileDetailSheet(
    profileId: String,
    session: AppSessionState,
    onDismiss: () -> Unit,
    onStartChat: (ConversationView) -> Unit,
) {
    var profile by remember(profileId) { mutableStateOf<ProfileSummary?>(null) }
    var connections by remember(profileId) { mutableStateOf<ProfileConnections?>(null) }
    var isLoading by remember(profileId) { mutableStateOf(true) }
    var isActing by remember(profileId) { mutableStateOf(false) }
    var errorMessage by remember(profileId) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    val isSelf = session.currentUser?.activeProfile?.id == profileId

    LaunchedEffect(profileId) {
        isLoading = true
        errorMessage = null
        try {
            profile = session.fetchProfile(profileId)
            connections = session.fetchProfileConnections(profileId)
        } catch (e: Exception) {
            errorMessage = e.message ?: "Unable to load profile."
        } finally {
            isLoading = false
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = UnaMetrics.space4)
                .padding(bottom = UnaMetrics.space6),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            errorMessage?.let { err ->
                Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }

            if (isLoading && profile == null) {
                Box(modifier = Modifier.padding(UnaMetrics.space6)) { CircularProgressIndicator() }
            } else {
                val p = profile ?: return@ModalBottomSheet
                UnaAvatarView(
                    url = session.resolveUrl(p.avatar),
                    fallbackName = p.displayName,
                    size = UnaMetrics.avatarXL,
                )

                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(p.displayName, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                    p.handle?.takeIf { it.isNotEmpty() }?.let { handle ->
                        Text("@$handle", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }

                p.about?.takeIf { it.isNotEmpty() }?.let { about ->
                    Text(
                        about,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        textAlign = TextAlign.Center,
                    )
                }

                connections?.let { conn ->
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(vertical = UnaMetrics.space1),
                        horizontalArrangement = Arrangement.SpaceEvenly,
                    ) {
                        ProfileStatColumn(value = conn.followers, label = "Followers")
                        ProfileStatColumn(value = conn.following, label = "Following")
                        ProfileStatColumn(value = conn.friends, label = "Friends")
                    }
                }

                if (session.currentUser != null && !isSelf) {
                    val relation = connections?.viewer
                    val isFollowing = relation?.following == true
                    val isFriends = relation?.friends == true
                    val isRequested = relation?.requestSent == true
                    val friendLabel = when {
                        isFriends -> "Friends"
                        isRequested -> "Requested"
                        else -> "Add Friend"
                    }

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                    ) {
                        if (isFollowing) {
                            OutlinedButton(
                                enabled = !isActing,
                                onClick = {
                                    scope.launch {
                                        isActing = true
                                        errorMessage = null
                                        try {
                                            session.toggleFollow(profileId, currentlyFollowing = true)
                                            connections = session.fetchProfileConnections(profileId)
                                        } catch (e: Exception) {
                                            errorMessage = e.message
                                        } finally {
                                            isActing = false
                                        }
                                    }
                                },
                                modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                            ) {
                                Text("Following")
                            }
                        } else {
                            Button(
                                enabled = !isActing,
                                onClick = {
                                    scope.launch {
                                        isActing = true
                                        errorMessage = null
                                        try {
                                            session.toggleFollow(profileId, currentlyFollowing = false)
                                            connections = session.fetchProfileConnections(profileId)
                                        } catch (e: Exception) {
                                            errorMessage = e.message
                                        } finally {
                                            isActing = false
                                        }
                                    }
                                },
                                modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                            ) {
                                Icon(Icons.Outlined.PersonAdd, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(UnaMetrics.space1))
                                Text("Follow")
                            }
                        }

                        OutlinedButton(
                            enabled = !isActing,
                            onClick = {
                                scope.launch {
                                    isActing = true
                                    errorMessage = null
                                    try {
                                        session.toggleFriend(profileId, currentlyActive = isFriends || isRequested)
                                        connections = session.fetchProfileConnections(profileId)
                                    } catch (e: Exception) {
                                        errorMessage = e.message
                                    } finally {
                                        isActing = false
                                    }
                                }
                            },
                            modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Text(friendLabel)
                        }
                    }

                    Button(
                        enabled = !isActing,
                        onClick = {
                            scope.launch {
                                isActing = true
                                errorMessage = null
                                try {
                                    val convo = session.startDirectChat(profileId)
                                    onDismiss()
                                    onStartChat(convo)
                                } catch (e: Exception) {
                                    errorMessage = e.message ?: "Unable to start conversation."
                                } finally {
                                    isActing = false
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Icon(Icons.Outlined.ChatBubbleOutline, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(UnaMetrics.space2))
                        Text("Message")
                    }
                } else if (session.currentUser != null && isSelf) {
                    Button(
                        onClick = {
                            onDismiss()
                            session.showEditProfileDialog = true
                        },
                        modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text(session.t("profile.edit"))
                    }
                } else if (session.currentUser == null) {
                    Text(
                        "Sign in on the Home tab to follow, friend, or message this member.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        textAlign = TextAlign.Center,
                    )
                }
            }
        }
    }
}

@Composable
private fun ProfileStatColumn(value: Int, label: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text("$value", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
