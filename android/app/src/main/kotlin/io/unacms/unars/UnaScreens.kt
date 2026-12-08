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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.FavoriteBorder
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Repeat
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.unacms.unacore.Activity
import io.unacms.unacore.ClientTypeInfo
import io.unacms.unacore.CommentView
import io.unacms.unacore.CreateTypeItemRequest
import io.unacms.unacore.FormField
import io.unacms.unacore.FormSpec
import io.unacms.unacore.KnownBlockKind
import io.unacms.unacore.KnownFormWidget
import io.unacms.unacore.KnownPushService
import io.unacms.unacore.KnownTypeFieldKind
import io.unacms.unacore.MediaView
import io.unacms.unacore.NotificationView
import io.unacms.unacore.OpenEnum
import io.unacms.unacore.PublicTypeInfo
import io.unacms.unacore.ResolvedBlock
import io.unacms.unacore.ResolvedPage
import io.unacms.unacore.TypeItemView
import io.unacms.unacore.UnaJson
import io.unacms.unacore.ViewerMe
import io.unacms.unacore.displayString
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.decodeFromJsonElement

private enum class RootTab(val labelKey: String, val iconName: String) {
    Home("tab.home", "home"),
    Feed("tab.feed", "flame"),
    Chat("tab.chat", "message-circle"),
    Explore("tab.explore", "search"),
    Settings("tab.settings", "settings"),
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun UnaRootScreen(session: AppSessionState) {
    var selectedType by remember { mutableStateOf<ClientTypeInfo?>(null) }
    var showPostComposer by remember { mutableStateOf(false) }
    var showNewChatDialog by remember { mutableStateOf(false) }
    var selectedActivity by remember { mutableStateOf<Activity?>(null) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(Unit) {
        session.bootstrap()
    }

    LaunchedEffect(session.deepLinkedType) {
        session.deepLinkedType?.let { linked ->
            selectedType = linked
            session.deepLinkedType = null
        }
    }

    val activeChat = session.activeChatConversation
    if (activeChat != null) {
        ChatThreadScreen(
            conversation = activeChat,
            session = session,
            onBack = { session.activeChatConversation = null },
        )
        return
    }

    val activeType = selectedType
    if (activeType != null) {
        CustomTypeDetailScreen(
            typeSummary = activeType,
            session = session,
            onBack = { selectedType = null },
        )
        return
    }

    val currentTab = RootTab.entries[session.selectedTab.coerceIn(0, RootTab.entries.lastIndex)]
    val title = if (currentTab == RootTab.Home) session.config.site.name else session.t(currentTab.labelKey)

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(title, fontWeight = FontWeight.SemiBold) },
                actions = {
                    if (currentTab == RootTab.Feed && session.currentUser != null) {
                        IconButton(onClick = { showPostComposer = true }) {
                            Icon(Icons.Outlined.Edit, contentDescription = "New Post")
                        }
                    }
                    if (currentTab == RootTab.Chat && session.currentUser != null) {
                        IconButton(onClick = { showNewChatDialog = true }) {
                            Icon(Icons.Outlined.Edit, contentDescription = "New Message")
                        }
                    }
                    IconButton(onClick = { session.showNotificationsSheet = true }) {
                        if (session.unreadNotificationsCount > 0) {
                            BadgedBox(badge = { Badge { Text("${session.unreadNotificationsCount}") } }) {
                                Icon(Icons.Outlined.Notifications, contentDescription = "Alerts")
                            }
                        } else {
                            Icon(Icons.Outlined.Notifications, contentDescription = "Alerts")
                        }
                    }
                    IconButton(onClick = { scope.launch { session.forceHotModeRefresh() } }) {
                        Icon(Icons.Outlined.Refresh, contentDescription = "Refresh")
                    }
                    IconButton(onClick = { session.showOperatorConsole = true }) {
                        Icon(Icons.Outlined.Terminal, contentDescription = "Operator Console")
                    }
                },
            )
        },
        bottomBar = {
            NavigationBar {
                RootTab.entries.forEachIndexed { index, tab ->
                    NavigationBarItem(
                        selected = session.selectedTab == index,
                        onClick = { session.selectedTab = index },
                        icon = {
                            val tabLabel = session.t(tab.labelKey)
                            val badgeCount = when (tab) {
                                RootTab.Chat -> session.unreadMessagesCount
                                else -> 0
                            }
                            if (badgeCount > 0) {
                                BadgedBox(badge = { Badge { Text("$badgeCount") } }) {
                                    Icon(unaMaterialIcon(tab.iconName), contentDescription = tabLabel)
                                }
                            } else {
                                Icon(unaMaterialIcon(tab.iconName), contentDescription = tabLabel)
                            }
                        },
                        label = { Text(session.t(tab.labelKey)) },
                    )
                }
            }
        },
    ) { padding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            when (currentTab) {
                RootTab.Home -> HomeTabContent(
                    session = session,
                    onOpenComments = { selectedActivity = it },
                    onOpenProfile = { session.selectedProfileId = it },
                )
                RootTab.Feed -> FeedScreen(
                    session = session,
                    onOpenComments = { selectedActivity = it },
                    onOpenProfile = { session.selectedProfileId = it },
                )
                RootTab.Chat -> ChatInboxScreen(
                    session = session,
                    onOpenConversation = { session.activeChatConversation = it },
                    onGoHome = { session.selectedTab = 0 },
                    onStartNewChat = { showNewChatDialog = true },
                )
                RootTab.Explore -> ExploreScreen(
                    session = session,
                    onOpenType = { selectedType = it },
                    onOpenProfile = { session.selectedProfileId = it },
                )
                RootTab.Settings -> SettingsOverviewScreen(session = session)
            }
        }
    }

    if (showPostComposer) {
        PostComposerDialog(
            session = session,
            onDismiss = { showPostComposer = false },
        )
    }

    if (showNewChatDialog) {
        NewChatPickerDialog(
            session = session,
            onDismiss = { showNewChatDialog = false },
            onStarted = { session.activeChatConversation = it },
        )
    }

    val activeActivity = selectedActivity
    if (activeActivity != null) {
        PostDetailSheet(
            activity = activeActivity,
            session = session,
            onDismiss = { selectedActivity = null },
        )
    }

    if (session.showNotificationsSheet) {
        ModalBottomSheet(onDismissRequest = { session.showNotificationsSheet = false }) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = UnaMetrics.space4, vertical = UnaMetrics.space2),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(session.t("nav.alerts"), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    if (session.currentUser != null && session.unreadNotificationsCount > 0) {
                        TextButton(onClick = { scope.launch { session.markAllNotificationsRead() } }) {
                            Text("Mark read")
                        }
                    }
                }
                Box(modifier = Modifier.fillMaxWidth().heightIn(min = 240.dp, max = 520.dp)) {
                    NotificationsScreen(session = session)
                }
            }
        }
    }

    val activeProfileId = session.selectedProfileId
    if (activeProfileId != null) {
        ProfileDetailSheet(
            profileId = activeProfileId,
            session = session,
            onDismiss = { session.selectedProfileId = null },
            onStartChat = { session.activeChatConversation = it },
        )
    }

    if (session.showOperatorConsole) {
        OperatorConsoleSheet(
            session = session,
            onDismiss = { session.showOperatorConsole = false },
        )
    }

    if (session.pendingTwoFactorChallenge != null) {
        TwoFactorChallengeDialog(session = session)
    }

    if (session.showEditProfileDialog) {
        EditProfileDialog(session = session, onDismiss = { session.showEditProfileDialog = false })
    }
}

@Composable
private fun TwoFactorChallengeDialog(session: AppSessionState) {
    var code by remember { mutableStateOf("") }
    var isVerifying by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    AlertDialog(
        onDismissRequest = { if (!isVerifying) session.cancelTwoFactor() },
        title = { Text("Two-factor verification") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3)) {
                Text(
                    "Enter the 6-digit code from your authenticator app, or a recovery code.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = code,
                    onValueChange = { code = it },
                    label = { Text("Verification code") },
                    placeholder = { Text("123456 or recovery code") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii),
                    modifier = Modifier.fillMaxWidth(),
                )
                errorMessage?.let { err ->
                    Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            Button(
                enabled = code.trim().isNotEmpty() && !isVerifying,
                onClick = {
                    scope.launch {
                        isVerifying = true
                        errorMessage = null
                        try {
                            session.verifyTwoFactor(code)
                        } catch (e: Exception) {
                            errorMessage = e.message ?: "Invalid verification code. Try again."
                        } finally {
                            isVerifying = false
                        }
                    }
                },
                modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
            ) {
                if (isVerifying) {
                    CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(UnaMetrics.space2))
                }
                Text("Verify")
            }
        },
        dismissButton = {
            TextButton(
                enabled = !isVerifying,
                onClick = { session.cancelTwoFactor() },
            ) {
                Text("Cancel")
            }
        },
    )
}

@Composable
private fun HomeTabContent(
    session: AppSessionState,
    onOpenComments: (Activity) -> Unit,
    onOpenProfile: (String) -> Unit,
) {
    val user = session.currentUser
    val page = session.homePage
    val scope = rememberCoroutineScope()

    if (user != null) {
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(UnaMetrics.space4),
            verticalArrangement = Arrangement.spacedBy(UnaMetrics.space4),
        ) {
            item { SignedInBannerCard(user = user, avatarUrl = session.resolveUrl(user.activeProfile?.avatar)) }
            if (page != null) {
                val nonLoginBlocks = page.cells.flatMap { it.blocks }
                    .filter { it.endpoint != "/api/v1/forms/identity.login" }
                items(nonLoginBlocks, key = { it.id }) { block ->
                    BlockContentView(block = block, onSubmitForm = { spec, values -> session.submitForm(spec, values) })
                }
            }
            if (session.feed.isNotEmpty()) {
                item {
                    Text(
                        text = "Recent activity",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                items(session.feed.take(10), key = { it.id }) { item ->
                    FeedActivityCard(
                        activity = item,
                        resolveUrl = { session.resolveUrl(it) },
                        isLiked = session.isLiked(item),
                        reactionCount = session.displayedReactionCount(item),
                        canInteract = session.config.features.reactionsEnabled,
                        canComment = session.config.features.commentsEnabled,
                        onLike = { scope.launch { session.toggleReaction(item) } },
                        onOpenComments = { onOpenComments(item) },
                        onOpenProfile = onOpenProfile,
                    )
                }
            }
        }
    } else if (page != null) {
        UnaPageView(
            page = page,
            onSubmitForm = { spec, values -> session.submitForm(spec, values) },
        )
    } else if (session.isLoading) {
        Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3)) {
                CircularProgressIndicator()
                Text("Connecting to ${session.config.site.name}…", style = MaterialTheme.typography.bodyMedium)
            }
        }
    } else {
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(UnaMetrics.space4),
            verticalArrangement = Arrangement.spacedBy(UnaMetrics.space4),
        ) {
            item {
                UnaCard {
                    Text(session.config.site.name, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.height(UnaMetrics.space2))
                    Text(
                        "una-rs ${session.config.server} · revision v${session.config.revision} (${session.configSource.label})",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    session.lastError?.let { err ->
                        Spacer(Modifier.height(UnaMetrics.space2))
                        Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                    Spacer(Modifier.height(UnaMetrics.space3))
                    Row(horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                        Button(
                            onClick = { scope.launch { session.forceHotModeRefresh() } },
                            modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Text("Retry")
                        }
                        OutlinedButton(
                            onClick = { session.showOperatorConsole = true },
                            modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Text("Operator Console")
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun UnaPageView(
    page: ResolvedPage,
    onSubmitForm: suspend (FormSpec, Map<String, JsonElement>) -> Unit,
) {
    val blocks = remember(page) { page.cells.flatMap { it.blocks } }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space4),
    ) {
        items(blocks, key = { it.id }) { block ->
            BlockContentView(block = block, onSubmitForm = onSubmitForm)
        }
    }
}

@Composable
fun BlockContentView(
    block: ResolvedBlock,
    onSubmitForm: suspend (FormSpec, Map<String, JsonElement>) -> Unit,
) {
    UnaCard {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
        ) {
            Icon(
                imageVector = unaMaterialIcon(block.icon),
                contentDescription = null,
                tint = MaterialTheme.colorScheme.primary,
            )
            Text(
                text = block.displayTitle,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
        }

        val desc = block.description
        if (!desc.isNullOrEmpty()) {
            Spacer(Modifier.height(UnaMetrics.space2))
            Text(desc, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }

        Spacer(Modifier.height(UnaMetrics.space3))

        val blockErr = block.error
        if (!blockErr.isNullOrEmpty()) {
            Text(blockErr, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        } else {
            when (block.kind) {
                OpenEnum.Known(KnownBlockKind.LayoutForm) -> {
                    val form = remember(block.data) {
                        block.data?.let { runCatching { UnaJson.decodeFromJsonElement<FormSpec>(it) }.getOrNull() }
                    }
                    if (form != null) {
                        UnaFormView(spec = form, onSubmit = onSubmitForm)
                    } else {
                        Text("Form schema unavailable.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                OpenEnum.Known(KnownBlockKind.LayoutText) -> {
                    Text(block.data?.displayString().orEmpty(), style = MaterialTheme.typography.bodyMedium)
                }
                else -> {
                    Surface(
                        color = MaterialTheme.colorScheme.secondaryContainer,
                        shape = RoundedCornerShape(50),
                    ) {
                        Text(
                            text = block.kind.rawValue,
                            modifier = Modifier.padding(horizontal = UnaMetrics.space2, vertical = UnaMetrics.space1),
                            style = MaterialTheme.typography.labelSmall,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                    val summary = block.data?.displayString().orEmpty()
                    if (summary.isNotEmpty()) {
                        Spacer(Modifier.height(UnaMetrics.space2))
                        Text(summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

@Composable
fun UnaFormView(
    spec: FormSpec,
    onSubmit: suspend (FormSpec, Map<String, JsonElement>) -> Unit,
) {
    val textValues = remember(spec.name) { mutableStateMapOf<String, String>() }
    val boolValues = remember(spec.name) { mutableStateMapOf<String, Boolean>() }
    var isSubmitting by remember { mutableStateOf(false) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var isError by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    val submitLabel = when (spec.name) {
        "identity.login" -> "Sign in"
        "identity.register" -> "Create account"
        else -> "Submit"
    }

    Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3)) {
        spec.fields.filter { it.widget != OpenEnum.Known(KnownFormWidget.Hidden) }.forEach { field ->
            FormFieldControl(
                field = field,
                textValue = textValues[field.field].orEmpty(),
                boolValue = boolValues[field.field] ?: false,
                onTextChange = { textValues[field.field] = it },
                onBoolChange = { boolValues[field.field] = it },
            )
        }

        statusMessage?.let { msg ->
            Text(
                text = msg,
                style = MaterialTheme.typography.bodySmall,
                color = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
            )
        }

        Button(
            onClick = {
                scope.launch {
                    isSubmitting = true
                    statusMessage = null
                    isError = false
                    val payload = buildMap<String, JsonElement> {
                        for (field in spec.fields) {
                            if (field.widget == OpenEnum.Known(KnownFormWidget.Hidden)) {
                                if (field.field == "client") put("client", JsonPrimitive("native"))
                                continue
                            }
                            if (field.widget == OpenEnum.Known(KnownFormWidget.Checkbox)) {
                                put(field.field, JsonPrimitive(boolValues[field.field] ?: false))
                            } else {
                                put(field.field, JsonPrimitive(textValues[field.field].orEmpty()))
                            }
                        }
                    }
                    try {
                        onSubmit(spec, payload)
                        statusMessage = "Submitted successfully."
                    } catch (e: Exception) {
                        isError = true
                        statusMessage = e.message ?: "Submission failed."
                    } finally {
                        isSubmitting = false
                    }
                }
            },
            enabled = spec.allowed && !isSubmitting,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = UnaMetrics.minTouchTarget),
        ) {
            if (isSubmitting) {
                CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(UnaMetrics.space2))
            }
            Text(submitLabel, fontWeight = FontWeight.SemiBold)
        }
    }
}

@Composable
private fun FormFieldControl(
    field: FormField,
    textValue: String,
    boolValue: Boolean,
    onTextChange: (String) -> Unit,
    onBoolChange: (Boolean) -> Unit,
) {
    when (field.widget) {
        OpenEnum.Known(KnownFormWidget.Checkbox) -> {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = UnaMetrics.minTouchTarget),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(field.displayLabel, style = MaterialTheme.typography.bodyMedium)
                Switch(checked = boolValue, onCheckedChange = onBoolChange)
            }
        }
        OpenEnum.Known(KnownFormWidget.Password) -> {
            OutlinedTextField(
                value = textValue,
                onValueChange = onTextChange,
                label = { Text(field.displayLabel) },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        OpenEnum.Known(KnownFormWidget.Email) -> {
            OutlinedTextField(
                value = textValue,
                onValueChange = onTextChange,
                label = { Text(field.displayLabel) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        OpenEnum.Known(KnownFormWidget.Textarea), OpenEnum.Known(KnownFormWidget.RichText) -> {
            OutlinedTextField(
                value = textValue,
                onValueChange = onTextChange,
                label = { Text(field.displayLabel) },
                minLines = 3,
                maxLines = 6,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        else -> {
            OutlinedTextField(
                value = textValue,
                onValueChange = onTextChange,
                label = { Text(field.displayLabel) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

@Composable
fun FeedScreen(
    session: AppSessionState,
    onOpenComments: (Activity) -> Unit = {},
    onOpenProfile: (String) -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
    ) {
        if (session.pendingWritesCount > 0) {
            item {
                UnaCard {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            "${session.pendingWritesCount} offline write(s) queued",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.tertiary,
                        )
                        OutlinedButton(onClick = { scope.launch { session.drainOutbox() } }) {
                            Text("Retry")
                        }
                    }
                }
            }
        }
        if (session.feed.isEmpty() && !session.isLoading) {
            item {
                EmptyStateCard(
                    title = "No activity yet",
                    description = session.lastError ?: "Tap retry or check your server connection.",
                    actionLabel = "Retry",
                    onAction = { scope.launch { session.forceHotModeRefresh() } },
                )
            }
        } else {
            items(session.feed, key = { it.id }) { item ->
                FeedActivityCard(
                    activity = item,
                    resolveUrl = { session.resolveUrl(it) },
                    isLiked = session.isLiked(item),
                    reactionCount = session.displayedReactionCount(item),
                    canInteract = session.currentUser != null && session.config.features.reactionsEnabled,
                    canComment = session.config.features.commentsEnabled,
                    onLike = { scope.launch { session.toggleReaction(item) } },
                    onOpenComments = { onOpenComments(item) },
                    onOpenProfile = onOpenProfile,
                )
            }
        }
    }
}

@Composable
fun FeedActivityCard(
    activity: Activity,
    resolveUrl: (String?) -> String? = { null },
    isLiked: Boolean = false,
    reactionCount: Long = activity.statsSummary?.reactions ?: 0L,
    canInteract: Boolean = false,
    canComment: Boolean = true,
    onLike: (() -> Unit)? = null,
    onOpenComments: (() -> Unit)? = null,
    onOpenProfile: ((String) -> Unit)? = null,
) {
    val actorName = activity.actor?.displayName ?: "Community Member"
    val actorId = activity.actor?.id
    val shortDate = activity.createdAt.take(10)

    UnaCard {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .then(
                    if (actorId != null && onOpenProfile != null) {
                        Modifier.clickable { onOpenProfile(actorId) }
                    } else {
                        Modifier
                    }
                ),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            UnaAvatarView(
                url = resolveUrl(activity.actor?.resolvedAvatarPath),
                fallbackName = actorName,
                size = UnaMetrics.avatarMD,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(actorName, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                val subtitle = buildString {
                    val handle = activity.actor?.handle
                    if (!handle.isNullOrEmpty()) append("@$handle · ")
                    append(activity.verb.rawValue)
                }
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }

        Spacer(Modifier.height(UnaMetrics.space2))

        val title = activity.cardTitle
        if (!title.isNullOrEmpty()) {
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(UnaMetrics.space1))
        }

        val body = activity.cardBody
        if (!body.isNullOrEmpty()) {
            Text(
                text = body,
                style = MaterialTheme.typography.bodyMedium,
                color = if (title == null) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 4,
                overflow = TextOverflow.Ellipsis,
            )
        } else if (title == null) {
            Text(activity.summaryText, style = MaterialTheme.typography.bodyMedium)
        }

        val media = activity.mediaAttachments
        if (media.isNotEmpty()) {
            Spacer(Modifier.height(UnaMetrics.space2))
            UnaMediaGalleryView(items = media, resolveUrl = resolveUrl)
        }

        Spacer(Modifier.height(UnaMetrics.space2))
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            val heartIcon = if (isLiked) Icons.Filled.Favorite else Icons.Outlined.FavoriteBorder
            val heartTint = if (isLiked) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant
            if (onLike != null && canInteract) {
                TextButton(
                    onClick = onLike,
                    contentPadding = PaddingValues(horizontal = UnaMetrics.space2),
                    modifier = Modifier.heightIn(min = UnaMetrics.controlSmall),
                ) {
                    Icon(heartIcon, contentDescription = if (isLiked) "Unlike post" else "Like post", modifier = Modifier.size(16.dp), tint = heartTint)
                    Spacer(Modifier.width(UnaMetrics.space1))
                    Text("$reactionCount", style = MaterialTheme.typography.labelMedium, color = heartTint)
                }
            } else {
                StatBadge(icon = heartIcon, count = reactionCount)
            }

            val commentsCount = activity.statsSummary?.comments ?: 0L
            if (onOpenComments != null && canComment) {
                TextButton(
                    onClick = onOpenComments,
                    contentPadding = PaddingValues(horizontal = UnaMetrics.space2),
                    modifier = Modifier.heightIn(min = UnaMetrics.controlSmall),
                ) {
                    Icon(Icons.Outlined.ChatBubbleOutline, contentDescription = "Comments", modifier = Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.width(UnaMetrics.space1))
                    Text("$commentsCount", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            } else {
                StatBadge(icon = Icons.Outlined.ChatBubbleOutline, count = commentsCount)
            }

            activity.statsSummary?.let { stats ->
                StatBadge(icon = Icons.Outlined.Repeat, count = stats.reposts)
            }
            Spacer(Modifier.weight(1f))
            Text(shortDate, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun PostComposerDialog(
    session: AppSessionState,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    var text by remember { mutableStateOf("") }
    var uploadedMedia by remember { mutableStateOf<List<MediaView>>(emptyList()) }
    var isUploading by remember { mutableStateOf(false) }
    var isPublishing by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    val mediaPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            isUploading = true
            errorMessage = null
            try {
                val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                    ?: error("Unable to read selected media.")
                val mime = context.contentResolver.getType(uri) ?: "image/jpeg"
                val ext = if (mime.contains("png")) "png" else if (mime.contains("video")) "mp4" else "jpg"
                val uploaded = session.uploadMedia(bytes, "upload.$ext", mime)
                uploadedMedia = uploadedMedia + uploaded
            } catch (e: Exception) {
                errorMessage = "Upload failed: ${e.message ?: "error"}"
            } finally {
                isUploading = false
            }
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New Post") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    label = { Text("What's new?") },
                    minLines = 3,
                    maxLines = 7,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (session.config.features.uploadsEnabled) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        OutlinedButton(
                            enabled = !isUploading,
                            onClick = {
                                mediaPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                            },
                            modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Icon(Icons.Outlined.PhotoLibrary, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(UnaMetrics.space1))
                            Text(if (isUploading) "Uploading…" else "Add Photo")
                        }
                        if (uploadedMedia.isNotEmpty()) {
                            TextButton(onClick = { uploadedMedia = emptyList() }) {
                                Text("Clear (${uploadedMedia.size})")
                            }
                        }
                    }
                    if (uploadedMedia.isNotEmpty()) {
                        UnaMediaGalleryView(
                            items = uploadedMedia,
                            resolveUrl = { session.resolveUrl(it) },
                            compact = true,
                        )
                    }
                }
                errorMessage?.let { err ->
                    Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            Button(
                enabled = (text.trim().isNotEmpty() || uploadedMedia.isNotEmpty()) && !isPublishing && !isUploading,
                onClick = {
                    scope.launch {
                        isPublishing = true
                        errorMessage = null
                        try {
                            session.publishFeedPost(
                                text = text.trim(),
                                mediaIds = uploadedMedia.map { it.id },
                            )
                            onDismiss()
                        } catch (e: Exception) {
                            errorMessage = "Queued offline or failed: ${e.message ?: "error"}"
                        } finally {
                            isPublishing = false
                        }
                    }
                },
            ) {
                Text("Post")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PostDetailSheet(
    activity: Activity,
    session: AppSessionState,
    onDismiss: () -> Unit,
) {
    var comments by remember { mutableStateOf<List<CommentView>>(emptyList()) }
    var draft by remember { mutableStateOf("") }
    var isLoading by remember { mutableStateOf(true) }
    var isSending by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(activity.contentId) {
        isLoading = true
        errorMessage = null
        try {
            comments = session.fetchComments(activity.contentId)
        } catch (e: Exception) {
            errorMessage = e.message ?: "Failed to load comments."
        } finally {
            isLoading = false
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = UnaMetrics.space4),
        ) {
            Text("Discussion", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(UnaMetrics.space3))

            LazyColumn(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f, fill = false),
                verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
            ) {
                item {
                    FeedActivityCard(
                        activity = activity,
                        isLiked = session.isLiked(activity),
                        reactionCount = session.displayedReactionCount(activity),
                        canInteract = session.currentUser != null && session.config.features.reactionsEnabled,
                        canComment = false,
                        onLike = { scope.launch { session.toggleReaction(activity) } },
                    )
                }
                item {
                    Text(
                        "Comments (${comments.size})",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                errorMessage?.let { err ->
                    item { Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
                }
                if (isLoading && comments.isEmpty()) {
                    item {
                        Box(modifier = Modifier.fillMaxWidth().padding(UnaMetrics.space4), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator()
                        }
                    }
                } else if (comments.isEmpty()) {
                    item {
                        Text(
                            "No comments yet. Start the conversation.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                } else {
                    items(comments, key = { it.id }) { comment ->
                        UnaCard {
                            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(comment.author?.displayName ?: "Member", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                Text(comment.createdAt.take(10), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Spacer(Modifier.height(UnaMetrics.space1))
                            Text(comment.body, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }

            if (session.currentUser != null && session.config.features.commentsEnabled) {
                Spacer(Modifier.height(UnaMetrics.space2))
                HorizontalDivider()
                Spacer(Modifier.height(UnaMetrics.space2))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                ) {
                    OutlinedTextField(
                        value = draft,
                        onValueChange = { draft = it },
                        placeholder = { Text("Write a comment…") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    IconButton(
                        enabled = draft.trim().isNotEmpty() && !isSending,
                        onClick = {
                            val trimmed = draft.trim()
                            if (trimmed.isEmpty()) return@IconButton
                            scope.launch {
                                isSending = true
                                errorMessage = null
                                try {
                                    val created = session.postComment(activity.contentId, trimmed)
                                    comments = comments + created
                                    draft = ""
                                } catch (e: Exception) {
                                    errorMessage = e.message ?: "Failed to post comment."
                                } finally {
                                    isSending = false
                                }
                            }
                        },
                    ) {
                        Icon(Icons.AutoMirrored.Outlined.Send, contentDescription = "Send comment")
                    }
                }
            }
            Spacer(Modifier.height(UnaMetrics.space6))
        }
    }
}

@Composable
fun NotificationsScreen(session: AppSessionState) {
    val scope = rememberCoroutineScope()
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
    ) {
        if (session.currentUser == null) {
            item {
                EmptyStateCard(
                    title = "Sign in for notifications",
                    description = "Sign in on the Home tab to receive real-time comments, reactions, and mentions.",
                    actionLabel = "Refresh",
                    onAction = { scope.launch { session.forceHotModeRefresh() } },
                )
            }
        } else if (session.notifications.isEmpty() && !session.isLoading) {
            item {
                EmptyStateCard(
                    title = "All caught up",
                    description = "New replies, likes, and mentions will appear here live.",
                    actionLabel = "Refresh",
                    onAction = { scope.launch { session.loadNotifications() } },
                )
            }
        } else {
            items(session.notifications, key = { it.id }) { note ->
                NotificationRowCard(note = note)
            }
        }
    }
}

@Composable
private fun NotificationRowCard(note: NotificationView) {
    val initials = (note.actor?.displayName ?: "U").replace("@", "").take(2).uppercase()
    UnaCard {
        Row(
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            Box(
                modifier = Modifier
                    .size(UnaMetrics.avatarMD)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.primaryContainer),
                contentAlignment = Alignment.Center,
            ) {
                Text(initials, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onPrimaryContainer)
            }
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = note.actionSummary,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = if (note.read) FontWeight.Normal else FontWeight.SemiBold,
                )
                note.item?.title?.takeIf { it.isNotEmpty() }?.let { title ->
                    Spacer(Modifier.height(UnaMetrics.space1))
                    Text(title, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
                }
                Spacer(Modifier.height(UnaMetrics.space1))
                Text(note.updatedAt.take(10), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (!note.read) {
                Box(
                    modifier = Modifier
                        .size(10.dp)
                        .clip(CircleShape)
                        .background(MaterialTheme.colorScheme.primary),
                )
            }
        }
    }
}

@Composable
private fun StatBadge(icon: androidx.compose.ui.graphics.vector.ImageVector, count: Long) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space1)) {
        Icon(icon, contentDescription = null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text("$count", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun CustomTypesScreen(
    session: AppSessionState,
    onOpenType: (ClientTypeInfo) -> Unit,
) {
    val scope = rememberCoroutineScope()
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
    ) {
        if (session.config.types.isEmpty()) {
            item {
                EmptyStateCard(
                    title = "No custom types enabled",
                    description = session.lastError ?: "Publish a custom type or install an App Pack in Studio, then refresh.",
                    actionLabel = "Refresh",
                    onAction = { scope.launch { session.forceHotModeRefresh() } },
                )
            }
        } else {
            items(session.config.types, key = { it.typeKey }) { typeInfo ->
                UnaCard(modifier = Modifier.clickable { onOpenType(typeInfo) }) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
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
                                unaMaterialIcon(typeInfo.icon),
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.onPrimaryContainer,
                            )
                        }
                        Column(modifier = Modifier.weight(1f)) {
                            Text(typeInfo.localizedPlural(), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                            val fieldWord = if (typeInfo.fieldCount == 1) "field" else "fields"
                            Text(
                                "${typeInfo.typeKey} · v${typeInfo.version} · ${typeInfo.fieldCount} $fieldWord",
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
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CustomTypeDetailScreen(
    typeSummary: ClientTypeInfo,
    session: AppSessionState,
    onBack: () -> Unit,
) {
    var schema by remember { mutableStateOf<PublicTypeInfo?>(null) }
    var items by remember { mutableStateOf<List<TypeItemView>>(emptyList()) }
    var isLoading by remember { mutableStateOf(true) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    var showComposer by remember { mutableStateOf(false) }

    LaunchedEffect(typeSummary.typeKey) {
        isLoading = true
        errorMessage = null
        try {
            schema = session.fetchPublicType(typeSummary.typeKey)
            items = session.fetchTypeItems(typeSummary.typeKey)
        } catch (e: Exception) {
            errorMessage = e.message ?: "Failed to load items."
        } finally {
            isLoading = false
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(typeSummary.localizedPlural()) },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = "Back")
                    }
                },
                actions = {
                    IconButton(onClick = { showComposer = true }, enabled = schema != null) {
                        Icon(Icons.Outlined.Add, contentDescription = "New ${typeSummary.localizedLabel()}")
                    }
                },
            )
        },
    ) { padding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
            contentPadding = PaddingValues(UnaMetrics.space4),
            verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            schema?.descriptionEn?.takeIf { it.isNotEmpty() }?.let { desc ->
                item {
                    Text(desc, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            errorMessage?.let { err ->
                item {
                    UnaCard {
                        Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            if (isLoading && items.isEmpty()) {
                item {
                    Box(modifier = Modifier.fillMaxWidth().padding(UnaMetrics.space8), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator()
                    }
                }
            } else if (items.isEmpty()) {
                item {
                    EmptyStateCard(
                        title = "No ${typeSummary.localizedPlural().lowercase()} yet",
                        description = "Tap + to publish the first ${typeSummary.localizedLabel().lowercase()}.",
                        actionLabel = "New ${typeSummary.localizedLabel()}",
                        onAction = { if (schema != null) showComposer = true },
                    )
                }
            } else {
                items(items, key = { it.id }) { item ->
                    UnaCard {
                        Text(item.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        item.body?.takeIf { it.isNotEmpty() }?.let { body ->
                            Spacer(Modifier.height(UnaMetrics.space1))
                            Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        if (item.fields.isNotEmpty()) {
                            Spacer(Modifier.height(UnaMetrics.space2))
                            LazyRow(horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                                items(item.fields.keys.sorted()) { key ->
                                    val rendered = item.fields[key]?.displayString().orEmpty()
                                    if (rendered.isNotEmpty()) {
                                        Surface(
                                            color = MaterialTheme.colorScheme.secondaryContainer,
                                            shape = RoundedCornerShape(50),
                                        ) {
                                            Text(
                                                "$key: $rendered",
                                                modifier = Modifier.padding(horizontal = UnaMetrics.space2, vertical = UnaMetrics.space1),
                                                style = MaterialTheme.typography.labelSmall,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    val activeSchema = schema
    if (showComposer && activeSchema != null) {
        TypeItemComposerDialog(
            schema = activeSchema,
            session = session,
            onDismiss = { showComposer = false },
            onCreated = { created ->
                items = listOf(created) + items
                showComposer = false
            },
        )
    }
}

@Composable
private fun TypeItemComposerDialog(
    schema: PublicTypeInfo,
    session: AppSessionState,
    onDismiss: () -> Unit,
    onCreated: (TypeItemView) -> Unit,
) {
    var title by remember { mutableStateOf("") }
    var body by remember { mutableStateOf("") }
    val fieldInputs = remember { mutableStateMapOf<String, String>() }
    var isSaving by remember { mutableStateOf(false) }
    var errorMessage by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New ${schema.labelEn}") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                OutlinedTextField(
                    value = title,
                    onValueChange = { title = it },
                    label = { Text("Title *") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = body,
                    onValueChange = { body = it },
                    label = { Text("Details") },
                    minLines = 2,
                    modifier = Modifier.fillMaxWidth(),
                )
                schema.fields.forEach { field ->
                    OutlinedTextField(
                        value = fieldInputs[field.name].orEmpty(),
                        onValueChange = { fieldInputs[field.name] = it },
                        label = { Text(if (field.required) "${field.labelEn} *" else field.labelEn) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                errorMessage?.let { err ->
                    Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            Button(
                enabled = title.trim().isNotEmpty() && !isSaving,
                onClick = {
                    scope.launch {
                        isSaving = true
                        errorMessage = null
                        val fields = buildMap<String, JsonElement> {
                            for (field in schema.fields) {
                                val raw = fieldInputs[field.name]?.trim().orEmpty()
                                if (raw.isEmpty()) continue
                                when (field.kind) {
                                    OpenEnum.Known(KnownTypeFieldKind.Number) -> {
                                        val num = raw.toLongOrNull()?.let { JsonPrimitive(it) }
                                            ?: raw.toDoubleOrNull()?.let { JsonPrimitive(it) }
                                            ?: JsonPrimitive(raw)
                                        put(field.name, num)
                                    }
                                    OpenEnum.Known(KnownTypeFieldKind.Boolean) -> {
                                        put(field.name, JsonPrimitive(raw.equals("true", true) || raw == "1" || raw.equals("yes", true)))
                                    }
                                    else -> put(field.name, JsonPrimitive(raw))
                                }
                            }
                        }
                        try {
                            val created = session.createTypeItem(
                                key = schema.typeKey,
                                request = CreateTypeItemRequest(
                                    title = title.trim(),
                                    body = body.trim().ifEmpty { null },
                                    fields = fields,
                                ),
                            )
                            onCreated(created)
                        } catch (e: Exception) {
                            errorMessage = e.message ?: "Publish failed."
                        } finally {
                            isSaving = false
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

@Composable
private fun SettingsOverviewScreen(session: AppSessionState) {
    val scope = rememberCoroutineScope()
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(UnaMetrics.space4),
        verticalArrangement = Arrangement.spacedBy(UnaMetrics.space4),
    ) {
        session.currentUser?.let { user ->
            item {
                UnaCard {
                    Text(session.t("settings.account"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.height(UnaMetrics.space2))
                    KeyValueRow("Profile", user.displayName)
                    user.activeProfile?.handle?.takeIf { it.isNotEmpty() }?.let { KeyValueRow("Handle", "@$it") }
                    KeyValueRow("Email", user.account.email)
                    if (user.studioRoles.isNotEmpty()) {
                        KeyValueRow("Studio Roles", user.studioRoles.joinToString(", "))
                    }
                    Spacer(Modifier.height(UnaMetrics.space3))
                    Button(
                        onClick = { session.showEditProfileDialog = true },
                        modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text(session.t("profile.edit"))
                    }
                    Spacer(Modifier.height(UnaMetrics.space2))
                    OutlinedButton(
                        onClick = { scope.launch { session.signOut() } },
                        modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text(session.t("settings.sign_out"), color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }

        item {
            UnaCard {
                Text(session.t("settings.language"), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.height(UnaMetrics.space2))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2),
                ) {
                    if (session.locale == "en") {
                        Button(
                            onClick = {},
                            modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                        ) { Text("English") }
                    } else {
                        OutlinedButton(
                            onClick = { scope.launch { session.setLocale("en") } },
                            modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                        ) { Text("English") }
                    }
                    if (session.locale == "ru") {
                        Button(
                            onClick = {},
                            modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                        ) { Text("Русский") }
                    } else {
                        OutlinedButton(
                            onClick = { scope.launch { session.setLocale("ru") } },
                            modifier = Modifier.weight(1f).heightIn(min = UnaMetrics.minTouchTarget),
                        ) { Text("Русский") }
                    }
                }
            }
        }

        item {
            UnaCard {
                Text("Server", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.height(UnaMetrics.space2))
                KeyValueRow("Endpoint", if (session.useFixtureMode) "Fixture Platform" else session.serverUrl)
                KeyValueRow("Version", session.config.server)
                KeyValueRow("Config Revision", "v${session.config.revision}")
                KeyValueRow("Config Source", session.configSource.label)
            }
        }

        item {
            UnaCard {
                Text("Feature Switches", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.height(UnaMetrics.space2))
                KeyValueRow("Comments", if (session.config.features.commentsEnabled) "On" else "Off")
                KeyValueRow("Reactions", if (session.config.features.reactionsEnabled) "On" else "Off")
                KeyValueRow("Uploads", if (session.config.features.uploadsEnabled) "On" else "Off")
                KeyValueRow("Reports", if (session.config.features.reportsEnabled) "On" else "Off")
                KeyValueRow("Member Agents", if (session.config.features.memberAgentsEnabled) "On" else "Off")
                KeyValueRow("Invite-Only Signup", if (session.config.features.inviteOnlySignup) "On" else "Off")
            }
        }

        item {
            UnaCard {
                Text("Push Notifications", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.height(UnaMetrics.space2))
                val providers = session.config.push.providers
                KeyValueRow("Server Providers", if (providers.isEmpty()) "None configured" else providers.joinToString(", "))
                KeyValueRow("Device Status", if (session.registeredPushDevice != null) "Registered" else "Not registered")
                if (session.currentUser != null && providers.contains("fcm")) {
                    Spacer(Modifier.height(UnaMetrics.space2))
                    if (session.registeredPushDevice != null) {
                        OutlinedButton(
                            onClick = { scope.launch { session.unregisterPushDevice() } },
                            modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Text("Unregister This Device", color = MaterialTheme.colorScheme.error)
                        }
                    } else {
                        Button(
                            onClick = {
                                scope.launch {
                                    runCatching {
                                        session.registerPushDevice(
                                            token = "fcm-${java.util.UUID.randomUUID().toString().replace("-", "")}",
                                            provider = OpenEnum.Known(KnownPushService.Fcm),
                                        )
                                    }
                                }
                            },
                            modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Text("Register FCM Device")
                        }
                    }
                }
            }
        }

        item {
            Button(
                onClick = { session.showOperatorConsole = true },
                modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
            ) {
                Icon(Icons.Outlined.Terminal, contentDescription = null)
                Spacer(Modifier.width(UnaMetrics.space2))
                Text("Open Operator Console")
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OperatorConsoleSheet(
    session: AppSessionState,
    onDismiss: () -> Unit,
) {
    var urlDraft by remember(session.serverUrl) { mutableStateOf(session.serverUrl) }
    var fixtureDraft by remember(session.useFixtureMode) { mutableStateOf(session.useFixtureMode) }
    val scope = rememberCoroutineScope()

    ModalBottomSheet(onDismissRequest = onDismiss) {
        LazyColumn(
            modifier = Modifier.fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = UnaMetrics.space4, vertical = UnaMetrics.space2),
            verticalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            item {
                Text("Operator Console", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                Text(
                    "Live Hot Mode configuration, governed agent approvals, and server switching.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            item {
                UnaCard {
                    KeyValueRow("Site", session.config.site.name)
                    KeyValueRow("Revision", "v${session.config.revision}")
                    KeyValueRow("Source", session.configSource.label)
                    KeyValueRow("Realtime WS", session.realtimeState.label)
                    KeyValueRow("Pending Outbox", "${session.pendingWritesCount}")
                    KeyValueRow("Modules", "${session.config.modules.size}")
                    KeyValueRow("Runtime Types", "${session.config.types.size}")
                    session.configETag?.let { KeyValueRow("ETag", it) }
                    Spacer(Modifier.height(UnaMetrics.space2))
                    Button(
                        onClick = { scope.launch { session.forceHotModeRefresh() } },
                        modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text("Force Hot Mode Refresh")
                    }
                    if (session.pendingWritesCount > 0) {
                        Spacer(Modifier.height(UnaMetrics.space2))
                        OutlinedButton(
                            onClick = { scope.launch { session.drainOutbox() } },
                            modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                        ) {
                            Text("Drain Offline Outbox")
                        }
                    }
                }
            }

            item {
                UnaCard {
                    Text("Offline Sync & Cache", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.height(UnaMetrics.space2))
                    KeyValueRow("Storage Engine", session.storageEngineName)
                    KeyValueRow("Sync Cursor", session.syncCursor ?: "None")
                    KeyValueRow("Cached Feed Items", "${session.cachedFeedCount}")
                    KeyValueRow("Pending Outbox", "${session.pendingWritesCount}")
                    Spacer(Modifier.height(UnaMetrics.space2))
                    OutlinedButton(
                        onClick = { scope.launch { session.clearLocalCache() } },
                        modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                    ) {
                        Text("Clear Local Cache", color = MaterialTheme.colorScheme.error)
                    }
                }
            }

            item {
                Text(
                    "Pending Agent Approvals (${session.pendingApprovals.size})",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                )
            }

            if (session.pendingApprovals.isEmpty()) {
                item {
                    Text(
                        "No pending high-severity approvals.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            } else {
                items(session.pendingApprovals, key = { it.id }) { approval ->
                    UnaCard {
                        Text(approval.toolName, style = MaterialTheme.typography.labelMedium, fontFamily = FontFamily.Monospace)
                        Spacer(Modifier.height(UnaMetrics.space1))
                        Text(approval.summary, style = MaterialTheme.typography.bodyMedium)
                        Text(
                            approval.digest,
                            style = MaterialTheme.typography.labelSmall,
                            fontFamily = FontFamily.Monospace,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.height(UnaMetrics.space2))
                        Row(horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space2)) {
                            Button(
                                onClick = { scope.launch { session.decideApproval(approval, approve = true) } },
                                modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                            ) {
                                Text("Approve")
                            }
                            OutlinedButton(
                                onClick = { scope.launch { session.decideApproval(approval, approve = false) } },
                                modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget),
                            ) {
                                Text("Reject", color = MaterialTheme.colorScheme.error)
                            }
                        }
                    }
                }
            }

            item {
                HorizontalDivider()
                Spacer(Modifier.height(UnaMetrics.space2))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text("Use In-Process Fixture", style = MaterialTheme.typography.bodyMedium)
                    Switch(checked = fixtureDraft, onCheckedChange = { fixtureDraft = it })
                }
                if (!fixtureDraft) {
                    Spacer(Modifier.height(UnaMetrics.space2))
                    OutlinedTextField(
                        value = urlDraft,
                        onValueChange = { urlDraft = it },
                        label = { Text("Server URL") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Spacer(Modifier.height(UnaMetrics.space2))
                Button(
                    onClick = { scope.launch { session.reconfigure(urlDraft, fixtureDraft) } },
                    modifier = Modifier.fillMaxWidth().heightIn(min = UnaMetrics.minTouchTarget),
                ) {
                    Text("Apply & Reconnect")
                }
                Spacer(Modifier.height(UnaMetrics.space6))
            }
        }
    }
}

@Composable
private fun SignedInBannerCard(user: ViewerMe, avatarUrl: String? = null) {
    UnaCard {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(UnaMetrics.space3),
        ) {
            UnaAvatarView(url = avatarUrl, fallbackName = user.displayName, size = UnaMetrics.avatarLG)
            Column {
                Text("Welcome, ${user.displayName}", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                val subtitle = user.activeProfile?.handle?.takeIf { it.isNotEmpty() }?.let { "@$it · ${user.account.email}" }
                    ?: user.account.email
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun EmptyStateCard(
    title: String,
    description: String,
    actionLabel: String,
    onAction: () -> Unit,
) {
    UnaCard {
        Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.height(UnaMetrics.space1))
        Text(description, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(UnaMetrics.space3))
        Button(onClick = onAction, modifier = Modifier.heightIn(min = UnaMetrics.minTouchTarget)) {
            Text(actionLabel)
        }
    }
}

@Composable
private fun KeyValueRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = UnaMetrics.space1),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
    }
}

@Composable
internal fun UnaCard(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Card(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(UnaMetrics.radiusCard),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
    ) {
        Column(modifier = Modifier.padding(UnaMetrics.space4)) {
            content()
        }
    }
}
