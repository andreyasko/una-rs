package io.unacms.unacore

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

// MARK: - Open Enums (Wire-Tolerant)

enum class KnownBlockKind(override val wireValue: String) : OpenStringRaw {
    LayoutForm("layout.form"),
    LayoutText("layout.text"),
    TimelineFeed("timeline.feed"),
    TypesList("types.list"),
    ProfilesDirectory("profiles.directory"),
    GroupsDirectory("groups.directory"),
    PostsList("posts.list"),
    EventsList("events.list"),
    DiscussionsList("discussions.list"),
}

object BlockKindSerializer : OpenEnumSerializer<KnownBlockKind>("BlockKind", KnownBlockKind.entries)
typealias BlockKind = @Serializable(with = BlockKindSerializer::class) OpenEnum<KnownBlockKind>

enum class KnownFormWidget(override val wireValue: String) : OpenStringRaw {
    Text("text"),
    Email("email"),
    Password("password"),
    Textarea("textarea"),
    RichText("rich_text"),
    Number("number"),
    Checkbox("checkbox"),
    Select("select"),
    Multiselect("multiselect"),
    Date("date"),
    Datetime("datetime"),
    Url("url"),
    File("file"),
    Hidden("hidden"),
    Audience("audience"),
}

object FormWidgetSerializer : OpenEnumSerializer<KnownFormWidget>("FormWidget", KnownFormWidget.entries)
typealias FormWidget = @Serializable(with = FormWidgetSerializer::class) OpenEnum<KnownFormWidget>

enum class KnownTypeFieldKind(override val wireValue: String) : OpenStringRaw {
    Text("text"),
    Number("number"),
    Boolean("boolean"),
    Date("date"),
    Choice("select"),
    Url("url"),
}

object TypeFieldKindSerializer : OpenEnumSerializer<KnownTypeFieldKind>("TypeFieldKind", KnownTypeFieldKind.entries)
typealias TypeFieldKind = @Serializable(with = TypeFieldKindSerializer::class) OpenEnum<KnownTypeFieldKind>

enum class KnownActivityVerb(override val wireValue: String) : OpenStringRaw {
    Posted("posted"),
    Created("created"),
    Shared("shared"),
    Reposted("reposted"),
    Commented("commented"),
    Joined("joined"),
    Updated("updated"),
}

object ActivityVerbSerializer : OpenEnumSerializer<KnownActivityVerb>("ActivityVerb", KnownActivityVerb.entries)
typealias ActivityVerb = @Serializable(with = ActivityVerbSerializer::class) OpenEnum<KnownActivityVerb>

enum class KnownMenuTargetType(override val wireValue: String) : OpenStringRaw {
    Route("route"),
    Url("url"),
    Action("action"),
}

object MenuTargetTypeSerializer : OpenEnumSerializer<KnownMenuTargetType>("MenuTargetType", KnownMenuTargetType.entries)
typealias MenuTargetType = @Serializable(with = MenuTargetTypeSerializer::class) OpenEnum<KnownMenuTargetType>

enum class KnownRealtimeFrameType(override val wireValue: String) : OpenStringRaw {
    Hello("hello"),
    Sync("sync"),
    Me("me"),
    ConfigChanged("config.changed"),
    SyncHint("sync.hint"),
    SyncChanges("sync.changes"),
    MessagesNew("messages.new"),
    MessagesRead("messages.read"),
    MessagesTyping("messages.typing"),
    Error("error"),
    Ping("ping"),
    Pong("pong"),
}

object RealtimeFrameTypeSerializer :
    OpenEnumSerializer<KnownRealtimeFrameType>("RealtimeFrameType", KnownRealtimeFrameType.entries)
typealias RealtimeFrameType = @Serializable(with = RealtimeFrameTypeSerializer::class) OpenEnum<KnownRealtimeFrameType>

enum class KnownConversationKind(override val wireValue: String) : OpenStringRaw {
    Direct("direct"),
    Group("group"),
    Channel("channel"),
}

object ConversationKindSerializer :
    OpenEnumSerializer<KnownConversationKind>("ConversationKind", KnownConversationKind.entries)
typealias ConversationKind = @Serializable(with = ConversationKindSerializer::class) OpenEnum<KnownConversationKind>

enum class KnownFriendStatus(override val wireValue: String) : OpenStringRaw {
    None("none"),
    Requested("requested"),
    Friends("friends"),
}

object FriendStatusSerializer :
    OpenEnumSerializer<KnownFriendStatus>("FriendStatus", KnownFriendStatus.entries)
typealias FriendStatus = @Serializable(with = FriendStatusSerializer::class) OpenEnum<KnownFriendStatus>

enum class KnownNotificationKind(override val wireValue: String) : OpenStringRaw {
    SocialComment("social.comment"),
    SocialReply("social.reply"),
    SocialReacted("social.reacted"),
    SocialMentioned("social.mentioned"),
    TimelineReposted("timeline.reposted"),
    GraphFollowed("graph.followed"),
    GraphBefriended("graph.befriended"),
    GraphFriendRequested("graph.friend_requested"),
    GroupsInvited("groups.invited"),
    GroupsApproved("groups.approved"),
    GroupsJoinRequested("groups.join_requested"),
    DiscussionsReply("discussions.reply"),
    InvitesJoined("invites.joined"),
}

object NotificationKindSerializer :
    OpenEnumSerializer<KnownNotificationKind>("NotificationKind", KnownNotificationKind.entries)
typealias NotificationKind = @Serializable(with = NotificationKindSerializer::class) OpenEnum<KnownNotificationKind>

enum class KnownApprovalStatus(override val wireValue: String) : OpenStringRaw {
    Pending("pending"),
    Approved("approved"),
    Rejected("rejected"),
    Expired("expired"),
    Executed("executed"),
}

object ApprovalStatusSerializer : OpenEnumSerializer<KnownApprovalStatus>("ApprovalStatus", KnownApprovalStatus.entries)
typealias ApprovalStatus = @Serializable(with = ApprovalStatusSerializer::class) OpenEnum<KnownApprovalStatus>

enum class KnownNavigationLayout(override val wireValue: String) : OpenStringRaw {
    Rail("rail"),
    Bar("bar"),
    Minimal("minimal"),
}

object NavigationLayoutSerializer :
    OpenEnumSerializer<KnownNavigationLayout>("NavigationLayout", KnownNavigationLayout.entries)
typealias NavigationLayout = @Serializable(with = NavigationLayoutSerializer::class) OpenEnum<KnownNavigationLayout>

enum class KnownMediaKind(override val wireValue: String) : OpenStringRaw {
    Image("image"),
    Video("video"),
    Audio("audio"),
    File("file"),
}

object MediaKindSerializer : OpenEnumSerializer<KnownMediaKind>("MediaKind", KnownMediaKind.entries)
typealias MediaKind = @Serializable(with = MediaKindSerializer::class) OpenEnum<KnownMediaKind>

enum class KnownMediaState(override val wireValue: String) : OpenStringRaw {
    Processing("processing"),
    Ready("ready"),
    Failed("failed"),
}

object MediaStateSerializer : OpenEnumSerializer<KnownMediaState>("MediaState", KnownMediaState.entries)
typealias MediaState = @Serializable(with = MediaStateSerializer::class) OpenEnum<KnownMediaState>

enum class KnownPushService(override val wireValue: String) : OpenStringRaw {
    Apns("apns"),
    Fcm("fcm"),
    OneSignal("onesignal"),
    WebPush("webpush"),
}

object PushServiceSerializer : OpenEnumSerializer<KnownPushService>("PushService", KnownPushService.entries)
typealias PushService = @Serializable(with = PushServiceSerializer::class) OpenEnum<KnownPushService>

enum class KnownGroupVisibility(override val wireValue: String) : OpenStringRaw {
    Public("public"),
    Closed("closed"),
    Secret("secret"),
}

object GroupVisibilitySerializer :
    OpenEnumSerializer<KnownGroupVisibility>("GroupVisibility", KnownGroupVisibility.entries)
typealias GroupVisibility = @Serializable(with = GroupVisibilitySerializer::class) OpenEnum<KnownGroupVisibility>

enum class KnownGroupJoinPolicy(override val wireValue: String) : OpenStringRaw {
    Open("open"),
    Approval("approval"),
    Invite("invite"),
}

object GroupJoinPolicySerializer :
    OpenEnumSerializer<KnownGroupJoinPolicy>("GroupJoinPolicy", KnownGroupJoinPolicy.entries)
typealias GroupJoinPolicy = @Serializable(with = GroupJoinPolicySerializer::class) OpenEnum<KnownGroupJoinPolicy>

enum class KnownMemberStatus(override val wireValue: String) : OpenStringRaw {
    Active("active"),
    Pending("pending"),
    Invited("invited"),
    Banned("banned"),
}

object MemberStatusSerializer :
    OpenEnumSerializer<KnownMemberStatus>("MemberStatus", KnownMemberStatus.entries)
typealias MemberStatus = @Serializable(with = MemberStatusSerializer::class) OpenEnum<KnownMemberStatus>

enum class KnownEventRsvpStatus(override val wireValue: String) : OpenStringRaw {
    Going("going"),
    Maybe("maybe"),
}

object EventRsvpStatusSerializer :
    OpenEnumSerializer<KnownEventRsvpStatus>("EventRsvpStatus", KnownEventRsvpStatus.entries)
typealias EventRsvpStatus = @Serializable(with = EventRsvpStatusSerializer::class) OpenEnum<KnownEventRsvpStatus>

enum class KnownLoginStatus(override val wireValue: String) : OpenStringRaw {
    SignedIn("signed_in"),
    TwoFactorRequired("two_factor_required"),
}

object LoginStatusSerializer : OpenEnumSerializer<KnownLoginStatus>("LoginStatus", KnownLoginStatus.entries)
typealias LoginStatus = @Serializable(with = LoginStatusSerializer::class) OpenEnum<KnownLoginStatus>

// MARK: - Client Configuration (GET /api/v1/configuration/client)

@Serializable
data class ModuleInfo(
    val name: String,
    val version: String,
)

@Serializable
data class SiteSummary(
    val name: String,
    @SerialName("default_locale") val defaultLocale: String = "en",
)

@Serializable
data class ClientFeatures(
    @SerialName("comments_enabled") val commentsEnabled: Boolean = true,
    @SerialName("reactions_enabled") val reactionsEnabled: Boolean = true,
    @SerialName("uploads_enabled") val uploadsEnabled: Boolean = true,
    @SerialName("reports_enabled") val reportsEnabled: Boolean = true,
    @SerialName("member_agents_enabled") val memberAgentsEnabled: Boolean = false,
    @SerialName("invite_only_signup") val inviteOnlySignup: Boolean = false,
)

@Serializable
data class ClientTypeInfo(
    @SerialName("type_key") val typeKey: String,
    val version: Int,
    @SerialName("label_en") val labelEn: String,
    @SerialName("label_ru") val labelRu: String,
    @SerialName("plural_en") val pluralEn: String,
    @SerialName("plural_ru") val pluralRu: String,
    val icon: String? = null,
    @SerialName("field_count") val fieldCount: Int = 0,
) {
    fun localizedLabel(locale: String = "en"): String =
        if (locale.startsWith("ru")) labelRu else labelEn

    fun localizedPlural(locale: String = "en"): String =
        if (locale.startsWith("ru")) pluralRu else pluralEn
}

@Serializable
data class RealtimeLimits(
    @SerialName("max_frame_bytes") val maxFrameBytes: Int = 524_288,
    @SerialName("max_holds") val maxHolds: Int = 2_000,
    @SerialName("max_topics") val maxTopics: Int = 16,
    @SerialName("list_limit") val listLimit: Int = 200,
    @SerialName("max_cursor_bytes") val maxCursorBytes: Int = 4_096,
    @SerialName("ping_seconds") val pingSeconds: Int = 30,
    @SerialName("max_connections_per_profile") val maxConnectionsPerProfile: Int = 8,
)

@Serializable
data class RealtimeConfig(
    val path: String = "/api/v1/realtime",
    val protocols: List<Int> = listOf(1),
    val limits: RealtimeLimits = RealtimeLimits(),
)

@Serializable
data class PushConfig(
    val providers: List<String> = emptyList(),
    @SerialName("vapid_public_key") val vapidPublicKey: String? = null,
)

@Serializable
data class OAuthProviderInfo(
    val slug: String,
    val name: String,
)

@Serializable
data class SignInConfig(
    val password: Boolean = true,
    val registration: Boolean = true,
    val providers: List<OAuthProviderInfo> = emptyList(),
)

@Serializable
data class ClientConfiguration(
    val revision: Int,
    val server: String,
    val site: SiteSummary,
    val modules: List<ModuleInfo> = emptyList(),
    val features: ClientFeatures = ClientFeatures(),
    val types: List<ClientTypeInfo> = emptyList(),
    val realtime: RealtimeConfig = RealtimeConfig(),
    val push: PushConfig = PushConfig(),
    @SerialName("sign_in") val signIn: SignInConfig = SignInConfig(),
    @SerialName("min_client") val minClient: Map<String, String> = emptyMap(),
) {
    companion object {
        val BundledDefault = ClientConfiguration(
            revision = 0,
            server = "0.6.0",
            site = SiteSummary(name = "UNA", defaultLocale = "en"),
            modules = listOf(
                ModuleInfo("timeline", "0.6.0"),
                ModuleInfo("posts", "0.6.0"),
                ModuleInfo("profiles", "0.6.0"),
                ModuleInfo("groups", "0.6.0"),
                ModuleInfo("types", "0.6.0"),
            ),
            features = ClientFeatures(),
            types = emptyList(),
            realtime = RealtimeConfig(),
            push = PushConfig(),
            signIn = SignInConfig(),
            minClient = emptyMap(),
        )
    }
}

// MARK: - Navigation & Layout

@Serializable
data class MenuTarget(
    val type: MenuTargetType,
    val path: String? = null,
    val url: String? = null,
)

@Serializable
data class MenuItem(
    val id: String,
    val label: String,
    @SerialName("label_key") val labelKey: String? = null,
    val icon: String? = null,
    val target: MenuTarget? = null,
    @SerialName("hidden_on") val hiddenOn: List<String>? = null,
    val count: Int? = null,
    val children: List<MenuItem>? = null,
)

@Serializable
data class Menu(
    val name: String? = null,
    val items: List<MenuItem> = emptyList(),
)

@Serializable
data class Navigation(
    val layout: NavigationLayout,
    @SerialName("bar_items") val barItems: Int? = null,
    val bar: Menu? = null,
    val rail: Menu? = null,
    val account: Menu? = null,
)

@Serializable
data class ResolvedBlock(
    val id: String,
    val kind: BlockKind,
    val title: String = "",
    @SerialName("title_key") val titleKey: String? = null,
    val description: String? = null,
    @SerialName("description_key") val descriptionKey: String? = null,
    val icon: String? = null,
    val endpoint: String? = null,
    val paged: Boolean? = null,
    val data: JsonElement? = null,
    val error: String? = null,
) {
    val displayTitle: String
        get() {
            if (title.isNotEmpty()) return title
            val key = titleKey
            if (!key.isNullOrEmpty()) {
                return key.substringAfterLast('.')
                    .replace('_', ' ')
                    .replaceFirstChar { it.uppercase() }
            }
            return kind.rawValue
        }
}

@Serializable
data class PageCell(
    val name: String,
    val blocks: List<ResolvedBlock> = emptyList(),
)

@Serializable
data class ResolvedPage(
    val id: String,
    val uri: String,
    val title: String = "",
    @SerialName("title_key") val titleKey: String? = null,
    val layout: String = "sidebar_right",
    val version: String? = null,
    val cells: List<PageCell> = emptyList(),
)

// MARK: - Forms

@Serializable
data class FormOption(
    val value: String,
    val label: String? = null,
    @SerialName("label_key") val labelKey: String? = null,
) {
    val displayLabel: String
        get() = label ?: value.replace('_', ' ').replaceFirstChar { it.uppercase() }
}

@Serializable
data class FormField(
    val field: String,
    val widget: FormWidget,
    val options: List<FormOption>? = null,
    val accept: String? = null,
    @SerialName("label_key") val labelKey: String? = null,
) {
    val displayLabel: String
        get() = this.field.replace('_', ' ').replaceFirstChar { it.uppercase() }
}

@Serializable
data class FormSpec(
    val name: String,
    val description: String? = null,
    val method: String = "POST",
    val action: String,
    val fields: List<FormField> = emptyList(),
    val allowed: Boolean = true,
    val values: Map<String, JsonElement>? = null,
)

// MARK: - Runtime Content Types

@Serializable
data class TypeFieldSpec(
    val name: String,
    @SerialName("label_en") val labelEn: String,
    @SerialName("label_ru") val labelRu: String,
    val kind: TypeFieldKind,
    val required: Boolean = false,
    val slot: String? = null,
    val choices: List<String> = emptyList(),
)

@Serializable
data class PublicTypeInfo(
    @SerialName("type_key") val typeKey: String,
    val version: Int,
    @SerialName("label_en") val labelEn: String,
    @SerialName("label_ru") val labelRu: String,
    @SerialName("plural_en") val pluralEn: String,
    @SerialName("plural_ru") val pluralRu: String,
    @SerialName("description_en") val descriptionEn: String? = null,
    @SerialName("description_ru") val descriptionRu: String? = null,
    val icon: String? = null,
    val fields: List<TypeFieldSpec> = emptyList(),
)

@Serializable
data class TypeItemView(
    val id: String,
    @SerialName("type_key") val typeKey: String,
    val title: String,
    val body: String? = null,
    val fields: Map<String, JsonElement> = emptyMap(),
    @SerialName("created_at") val createdAt: String,
    @SerialName("author_id") val authorId: String? = null,
)

@Serializable
data class CreateTypeItemRequest(
    val title: String,
    val body: String? = null,
    val fields: Map<String, JsonElement> = emptyMap(),
)

// MARK: - Feeds & Keyset Pagination

@Serializable
data class KeysetPage<T>(
    val items: List<T> = emptyList(),
    @SerialName("next_cursor") val nextCursor: String? = null,
)

@Serializable
data class ActivityActor(
    val id: String,
    val name: String? = null,
    @SerialName("display_name") val displayNameRaw: String? = null,
    val handle: String? = null,
    @SerialName("avatar_url") val avatarUrl: String? = null,
    val avatar: String? = null,
) {
    val displayName: String
        get() = when {
            !displayNameRaw.isNullOrEmpty() -> displayNameRaw
            !name.isNullOrEmpty() -> name
            !handle.isNullOrEmpty() -> "@$handle"
            else -> "Member"
        }

    val resolvedAvatarPath: String?
        get() = avatar ?: avatarUrl
}

data class ActivityStats(
    val reactions: Long,
    val comments: Long,
    val reposts: Long,
)

@Serializable
data class Activity(
    val id: String,
    val verb: ActivityVerb,
    @SerialName("created_at") val createdAt: String,
    val actor: ActivityActor? = null,
    @SerialName("object") val obj: JsonElement? = null,
    val pinned: Boolean = false,
    val promoted: Boolean = false,
    val sticky: Boolean = false,
    val version: String? = null,
) {
    val contentId: String
        get() {
            val map = obj as? JsonObject ?: return id
            return (map["id"] as? JsonPrimitive)?.contentOrNull ?: id
        }

    val viewerReactionKind: String?
        get() {
            val map = obj as? JsonObject ?: return null
            val viewer = map["viewer"] as? JsonObject ?: return null
            return (viewer["reaction"] as? JsonPrimitive)?.contentOrNull
        }

    val cardTitle: String?
        get() {
            val map = obj as? JsonObject ?: return null
            val card = map["card"] as? JsonObject
            val nested = (card?.get("title") as? JsonPrimitive)?.contentOrNull
            if (!nested.isNullOrEmpty()) return nested
            val top = (map["title"] as? JsonPrimitive)?.contentOrNull
            return if (!top.isNullOrEmpty()) top else null
        }

    val cardBody: String?
        get() {
            val map = obj as? JsonObject ?: return null
            val card = map["card"] as? JsonObject
            val nested = (card?.get("text") as? JsonPrimitive)?.contentOrNull
            if (!nested.isNullOrEmpty()) return nested
            for (key in listOf("text", "body", "excerpt")) {
                val value = (map[key] as? JsonPrimitive)?.contentOrNull
                if (!value.isNullOrEmpty()) return value
            }
            return null
        }

    val statsSummary: ActivityStats?
        get() {
            val map = obj as? JsonObject ?: return null
            val stats = map["stats"] as? JsonObject ?: return null
            return ActivityStats(
                reactions = stats["reactions"]?.jsonPrimitive?.longOrNull ?: 0L,
                comments = stats["comments"]?.jsonPrimitive?.longOrNull ?: 0L,
                reposts = stats["reposts"]?.jsonPrimitive?.longOrNull ?: 0L,
            )
        }

    val summaryText: String
        get() = cardTitle ?: cardBody ?: "${actor?.displayName ?: "Member"} ${verb.rawValue}"

    val mediaAttachments: List<MediaView>
        get() {
            val map = obj as? JsonObject ?: return emptyList()
            val arr = map["media"] ?: return emptyList()
            return runCatching {
                UnaJson.decodeFromJsonElement(
                    kotlinx.serialization.builtins.ListSerializer(MediaView.serializer()),
                    arr,
                )
            }.getOrDefault(emptyList())
        }
}

// MARK: - Realtime & Operator Console

@Serializable
data class RealtimeFrame(
    val type: RealtimeFrameType,
    val revision: Int? = null,
    val reason: String? = null,
    val data: JsonElement? = null,
) {
    val effectiveRevision: Int?
        get() {
            if (revision != null) return revision
            val nested = (data as? JsonObject)?.get("revision") as? JsonPrimitive
            return nested?.longOrNull?.toInt()
        }

    val syncCursor: String?
        get() = ((data as? JsonObject)?.get("cursor") as? JsonPrimitive)?.contentOrNull

    val notificationBadgeCount: Int?
        get() {
            val badges = (data as? JsonObject)?.get("badges") as? JsonObject ?: return null
            return (badges["notifications"] as? JsonPrimitive)?.longOrNull?.toInt()
        }

    val messagesBadgeCount: Int?
        get() {
            val badges = (data as? JsonObject)?.get("badges") as? JsonObject ?: return null
            return (badges["messages"] as? JsonPrimitive)?.longOrNull?.toInt()
        }

    val conversationId: String?
        get() = ((data as? JsonObject)?.get("conversation_id") as? JsonPrimitive)?.contentOrNull
}

// MARK: - Messenger / Direct Chat (/conversations/*)

@Serializable
data class ConversationLastMessage(
    val id: String,
    @SerialName("author_id") val authorId: String? = null,
    val text: String = "",
    @SerialName("created_at") val createdAt: String,
    val deleted: Boolean = false,
)

@Serializable
data class ConversationView(
    val id: String,
    val kind: ConversationKind = OpenEnum.Known(KnownConversationKind.Direct),
    val title: String? = null,
    val members: List<ProfileSummary> = emptyList(),
    @SerialName("member_count") val memberCount: Long = 2L,
    @SerialName("last_message") val lastMessage: ConversationLastMessage? = null,
    val unread: Long = 0L,
    val mentions: Long = 0L,
    @SerialName("created_at") val createdAt: String,
    @SerialName("updated_at") val updatedAt: String,
    val version: String? = null,
) {
    fun displayTitle(viewerProfileId: String?): String {
        if (!title.isNullOrEmpty()) return title
        val others = members.filter { it.id != viewerProfileId }
        if (others.isNotEmpty()) return others.joinToString(", ") { it.displayName }
        return members.firstOrNull()?.displayName ?: "Conversation"
    }
}

@Serializable
data class ChatMessageView(
    val id: String,
    @SerialName("conversation_id") val conversationId: String,
    val author: ProfileSummary? = null,
    @SerialName("body_html") val bodyHtml: String = "",
    val text: String = "",
    val media: List<MediaView> = emptyList(),
    @SerialName("created_at") val createdAt: String,
    @SerialName("edited_at") val editedAt: String? = null,
    val deleted: Boolean = false,
)

@Serializable
data class StartConversationRequest(
    @SerialName("member_ids") val memberIds: List<String>,
)

@Serializable
data class SendMessageRequest(
    val text: String? = null,
    @SerialName("media_ids") val mediaIds: List<String>? = null,
)

@Serializable
data class ConversationReadRequest(
    @SerialName("message_id") val messageId: String,
)

// MARK: - Profiles, Connections & Global Search

@Serializable
data class ProfileSummary(
    val id: String,
    val kind: String? = "person",
    val handle: String? = null,
    @SerialName("display_name") val displayNameRaw: String = "",
    val about: String? = null,
    val avatar: String? = null,
    val featured: Boolean? = false,
) {
    val displayName: String
        get() = when {
            displayNameRaw.isNotEmpty() -> displayNameRaw
            !handle.isNullOrEmpty() -> "@$handle"
            else -> "Member"
        }
}

@Serializable
data class ProfileRelation(
    val following: Boolean = false,
    @SerialName("followed_by") val followedBy: Boolean = false,
    val friends: Boolean = false,
    @SerialName("request_sent") val requestSent: Boolean = false,
    @SerialName("request_received") val requestReceived: Boolean = false,
    val blocking: Boolean = false,
    val muting: Boolean = false,
)

@Serializable
data class ProfileConnections(
    val followers: Int = 0,
    val following: Int = 0,
    val friends: Int = 0,
    @SerialName("can_contact") val canContact: Boolean = false,
    val viewer: ProfileRelation? = null,
)

@Serializable
data class FriendResult(
    val status: FriendStatus,
)

@Serializable
data class SearchContentCard(
    val title: String? = null,
    val text: String? = null,
)

@Serializable
data class SearchContentHit(
    val id: String,
    val kind: String,
    val author: ProfileSummary? = null,
    val card: SearchContentCard? = null,
    @SerialName("published_at") val publishedAt: String? = null,
) {
    val displayTitle: String
        get() = when {
            !card?.title.isNullOrEmpty() -> card?.title.orEmpty()
            !card?.text.isNullOrEmpty() -> card?.text.orEmpty()
            else -> kind.replace('_', ' ').replaceFirstChar { it.uppercase() }
        }
}

// MARK: - Groups, Events, Discussions & Profile Editing

@Serializable
data class GroupViewerMembership(
    val status: MemberStatus,
    val role: String = "member",
    @SerialName("can_post") val canPost: Boolean = true,
    @SerialName("can_edit") val canEdit: Boolean = false,
)

@Serializable
data class GroupView(
    val id: String,
    val handle: String? = null,
    @SerialName("display_name") val displayName: String,
    val about: String = "",
    val visibility: GroupVisibility = OpenEnum.Known(KnownGroupVisibility.Public),
    @SerialName("join_policy") val joinPolicy: GroupJoinPolicy = OpenEnum.Known(KnownGroupJoinPolicy.Open),
    @SerialName("member_count") val memberCount: Int = 0,
    val featured: Boolean = false,
    val viewer: GroupViewerMembership? = null,
    @SerialName("created_at") val createdAt: String = "",
)

@Serializable
data class JoinGroupRequest(
    val token: String? = null,
)

@Serializable
data class JoinGroupResult(
    val status: MemberStatus,
)

@Serializable
data class EventViewerState(
    val rsvp: EventRsvpStatus? = null,
    val favorited: Boolean = false,
    @SerialName("can_comment") val canComment: Boolean = true,
)

@Serializable
data class EventView(
    val id: String,
    val title: String,
    val summary: String = "",
    val author: ProfileSummary? = null,
    val cover: MediaView? = null,
    @SerialName("starts_at") val startsAt: String,
    @SerialName("ends_at") val endsAt: String? = null,
    @SerialName("all_day") val allDay: Boolean = false,
    val timezone: String = "UTC",
    val location: String? = null,
    @SerialName("online_url") val onlineUrl: String? = null,
    val capacity: Int? = null,
    @SerialName("going_count") val goingCount: Int = 0,
    val viewer: EventViewerState? = null,
)

@Serializable
data class EventRsvpRequest(
    val status: EventRsvpStatus,
)

@Serializable
data class DiscussionStats(
    val replies: Int = 0,
    val reactions: Int = 0,
    val views: Long = 0L,
    val score: Int = 0,
)

@Serializable
data class DiscussionView(
    val id: String,
    val title: String,
    val excerpt: String = "",
    @SerialName("body_html") val bodyHtml: String? = null,
    val author: ProfileSummary? = null,
    val pinned: Boolean = false,
    val locked: Boolean = false,
    val resolved: Boolean = false,
    val stats: DiscussionStats = DiscussionStats(),
    @SerialName("last_activity_at") val lastActivityAt: String = "",
    @SerialName("created_at") val createdAt: String = "",
)

@Serializable
data class NewDiscussionRequest(
    val title: String,
    @SerialName("body_html") val bodyHtml: String,
    val audience: String? = "public",
) {
    companion object {
        fun fromPlainText(title: String, body: String, audience: String? = "public"): NewDiscussionRequest {
            val escaped = body
                .replace("&", "&amp;")
                .replace("<", "&lt;")
                .replace(">", "&gt;")
                .replace("\n", "<br>")
            return NewDiscussionRequest(title = title, bodyHtml = "<p>$escaped</p>", audience = audience)
        }
    }
}

@Serializable
data class UpdateProfileRequest(
    @SerialName("display_name") val displayName: String? = null,
    val handle: String? = null,
    val about: String? = null,
)

@Serializable
data class UpdateAccountRequest(
    val locale: String? = null,
)

// MARK: - Media Uploads & Push Device Registration

@Serializable
data class MediaVariant(
    val url: String,
    val width: Int,
    val height: Int,
)

@Serializable
data class MediaView(
    val id: String,
    val kind: MediaKind = OpenEnum.Known(KnownMediaKind.Image),
    val mime: String = "image/jpeg",
    val size: Long = 0L,
    val width: Int? = null,
    val height: Int? = null,
    val state: MediaState = OpenEnum.Known(KnownMediaState.Ready),
    @SerialName("original_name") val originalName: String = "upload.jpg",
    @SerialName("duration_ms") val durationMs: Int? = null,
    val url: String,
    @SerialName("download_url") val downloadUrl: String = url,
    val variants: Map<String, MediaVariant> = emptyMap(),
) {
    val isImage: Boolean get() = kind == OpenEnum.Known(KnownMediaKind.Image)
    val isVideo: Boolean get() = kind == OpenEnum.Known(KnownMediaKind.Video)

    val previewPath: String
        get() = variants["medium"]?.url
            ?: variants["large"]?.url
            ?: variants["thumb"]?.url
            ?: variants["poster"]?.url
            ?: url

    val fullPath: String
        get() = if (isVideo) variants["mp4"]?.url ?: url else variants["large"]?.url ?: url
}

@Serializable
data class RegisterPushDeviceRequest(
    val provider: PushService,
    val token: String,
    val app: String? = null,
    val locale: String? = null,
)

@Serializable
data class PushDeviceView(
    val id: String,
    val provider: PushService,
    val app: String? = null,
    val locale: String? = null,
    @SerialName("created_at") val createdAt: String,
    @SerialName("last_used_at") val lastUsedAt: String,
)

// MARK: - Feed Composer, Reactions, Comments & Notifications

@Serializable
data class NewFeedPostRequest(
    @SerialName("body_html") val bodyHtml: String? = null,
    @SerialName("media_ids") val mediaIds: List<String>? = null,
    val audience: String? = "public",
) {
    companion object {
        fun fromPlainText(
            text: String?,
            mediaIds: List<String>? = null,
            audience: String? = "public",
        ): NewFeedPostRequest {
            val trimmed = text?.trim().orEmpty()
            val html = if (trimmed.isEmpty()) {
                null
            } else {
                val escaped = trimmed
                    .replace("&", "&amp;")
                    .replace("<", "&lt;")
                    .replace(">", "&gt;")
                    .replace("\n", "<br>")
                "<p>$escaped</p>"
            }
            val ids = mediaIds?.takeIf { it.isNotEmpty() }
            return NewFeedPostRequest(bodyHtml = html, mediaIds = ids, audience = audience)
        }
    }
}

@Serializable
data class ReactRequest(
    val kind: String = "like",
)

@Serializable
data class NewCommentRequest(
    val body: String,
    @SerialName("parent_id") val parentId: String? = null,
)

@Serializable
data class CommentView(
    val id: String,
    @SerialName("target_id") val targetId: String,
    @SerialName("parent_id") val parentId: String? = null,
    val depth: Int = 0,
    val author: ActivityActor? = null,
    val body: String,
    val replies: Int = 0,
    val pinned: Boolean = false,
    @SerialName("created_at") val createdAt: String,
)

@Serializable
data class NotificationItemRef(
    val id: String,
    val kind: String,
    val path: String? = null,
    val title: String? = null,
)

@Serializable
data class NotificationView(
    val id: String,
    val kind: NotificationKind,
    val actor: ActivityActor? = null,
    val actors: Int = 1,
    @SerialName("object_id") val objectId: String? = null,
    val item: NotificationItemRef? = null,
    val read: Boolean = false,
    @SerialName("created_at") val createdAt: String,
    @SerialName("updated_at") val updatedAt: String,
) {
    val actionSummary: String
        get() {
            val who = actor?.displayName ?: "Someone"
            val extra = if (actors > 1) {
                " and ${actors - 1} other${if (actors == 2) "" else "s"}"
            } else {
                ""
            }
            val verb = when (val k = kind) {
                is OpenEnum.Known -> when (k.value) {
                    KnownNotificationKind.SocialComment -> "commented on your post"
                    KnownNotificationKind.SocialReply -> "replied to your comment"
                    KnownNotificationKind.SocialReacted -> "reacted to your post"
                    KnownNotificationKind.SocialMentioned -> "mentioned you"
                    KnownNotificationKind.TimelineReposted -> "reposted your post"
                    KnownNotificationKind.GraphFollowed -> "followed you"
                    KnownNotificationKind.GraphBefriended -> "became friends with you"
                    KnownNotificationKind.GraphFriendRequested -> "sent you a friend request"
                    KnownNotificationKind.GroupsInvited -> "invited you to a group"
                    KnownNotificationKind.GroupsApproved -> "approved your group request"
                    KnownNotificationKind.GroupsJoinRequested -> "requested to join your group"
                    KnownNotificationKind.DiscussionsReply -> "replied to your discussion"
                    KnownNotificationKind.InvitesJoined -> "joined via your invite"
                }
                is OpenEnum.Unknown -> k.raw.replace('.', ' ')
            }
            return "$who$extra $verb"
        }
}

@Serializable
data class UnreadCountResponse(
    val unread: Long,
)

@Serializable
data class MarkNotificationsReadRequest(
    val ids: List<String>? = null,
)

@Serializable
data class AgentApprovalInfo(
    val id: String,
    @SerialName("tool_name") val toolName: String,
    val summary: String,
    val digest: String,
    val status: ApprovalStatus,
    @SerialName("created_at") val createdAt: String,
)

@Serializable
data class AgentApprovalDecisionRequest(
    val approve: Boolean,
    val digest: String,
    val note: String? = null,
)

// MARK: - Auth & Viewer Session

@Serializable
data class SessionInfo(
    @SerialName("session_id") val sessionId: String,
    @SerialName("expires_at") val expiresAt: String,
    @SerialName("csrf_token") val csrfToken: String? = null,
    val token: String? = null,
)

@Serializable
data class LoginResult(
    val status: LoginStatus,
    val session: SessionInfo? = null,
    val challenge: String? = null,
)

@Serializable
data class TwoFactorVerifyRequest(
    val challenge: String,
    val code: String,
)

@Serializable
data class ViewerAccount(
    val id: String,
    val email: String,
    @SerialName("email_verified") val emailVerified: Boolean = true,
    val locale: String = "en",
)

@Serializable
data class ViewerProfile(
    val id: String,
    @SerialName("display_name") val displayName: String,
    val handle: String? = null,
    val avatar: String? = null,
)

@Serializable
data class ViewerMe(
    val account: ViewerAccount,
    @SerialName("active_profile_id") val activeProfileId: String? = null,
    val profiles: List<ViewerProfile> = emptyList(),
    @SerialName("studio_roles") val studioRoles: List<String> = emptyList(),
    val permissions: List<String> = emptyList(),
) {
    val activeProfile: ViewerProfile?
        get() = activeProfileId?.let { id -> profiles.firstOrNull { it.id == id } }
            ?: profiles.firstOrNull()

    val displayName: String
        get() = activeProfile?.displayName ?: account.email
}

// MARK: - RFC 9457 Problem Document

@Serializable
data class ProblemDocument(
    val type: String? = null,
    val title: String? = null,
    val status: Int? = null,
    val code: String,
    val detail: String? = null,
)
