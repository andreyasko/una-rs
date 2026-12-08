import Foundation

// MARK: - Open Enums (Wire-Tolerant)

public enum KnownBlockKind: String, OpenStringRaw {
    case layoutForm = "layout.form"
    case layoutText = "layout.text"
    case timelineFeed = "timeline.feed"
    case typesList = "types.list"
    case profilesDirectory = "profiles.directory"
    case groupsDirectory = "groups.directory"
    case postsList = "posts.list"
    case eventsList = "events.list"
    case discussionsList = "discussions.list"
}
public typealias BlockKind = OpenEnum<KnownBlockKind>

public enum KnownFormWidget: String, OpenStringRaw {
    case text
    case email
    case password
    case textarea
    case richText = "rich_text"
    case number
    case checkbox
    case select
    case multiselect
    case date
    case datetime
    case url
    case file
    case hidden
    case audience
}
public typealias FormWidget = OpenEnum<KnownFormWidget>

public enum KnownTypeFieldKind: String, OpenStringRaw {
    case text
    case number
    case boolean
    case date
    case choice = "select"
    case url
}
public typealias TypeFieldKind = OpenEnum<KnownTypeFieldKind>

public enum KnownActivityVerb: String, OpenStringRaw {
    case posted
    case created
    case shared
    case reposted
    case commented
    case joined
    case updated
}
public typealias ActivityVerb = OpenEnum<KnownActivityVerb>

public enum KnownMenuTargetType: String, OpenStringRaw {
    case route
    case url
    case action
}
public typealias MenuTargetType = OpenEnum<KnownMenuTargetType>

public enum KnownRealtimeFrameType: String, OpenStringRaw {
    case hello
    case sync
    case me
    case configChanged = "config.changed"
    case syncHint = "sync.hint"
    case syncChanges = "sync.changes"
    case messagesNew = "messages.new"
    case messagesRead = "messages.read"
    case messagesTyping = "messages.typing"
    case error
    case ping
    case pong
}
public typealias RealtimeFrameType = OpenEnum<KnownRealtimeFrameType>

public enum KnownConversationKind: String, OpenStringRaw {
    case direct
    case group
}
public typealias ConversationKind = OpenEnum<KnownConversationKind>

public enum KnownFriendStatus: String, OpenStringRaw {
    case requested
    case friends
    case none
}
public typealias FriendStatus = OpenEnum<KnownFriendStatus>

public enum KnownNotificationKind: String, OpenStringRaw {
    case socialComment = "social.comment"
    case socialReply = "social.reply"
    case socialReacted = "social.reacted"
    case socialMentioned = "social.mentioned"
    case timelineReposted = "timeline.reposted"
    case graphFollowed = "graph.followed"
    case graphBefriended = "graph.befriended"
    case graphFriendRequested = "graph.friend_requested"
    case groupsInvited = "groups.invited"
    case groupsApproved = "groups.approved"
    case groupsJoinRequested = "groups.join_requested"
    case discussionsReply = "discussions.reply"
    case invitesJoined = "invites.joined"
}
public typealias NotificationKind = OpenEnum<KnownNotificationKind>

public enum KnownApprovalStatus: String, OpenStringRaw {
    case pending
    case approved
    case rejected
    case expired
    case executed
}
public typealias ApprovalStatus = OpenEnum<KnownApprovalStatus>

public enum KnownNavigationLayout: String, OpenStringRaw {
    case rail
    case bar
    case minimal
}
public typealias NavigationLayout = OpenEnum<KnownNavigationLayout>

public enum KnownMediaKind: String, OpenStringRaw {
    case image
    case video
    case audio
    case file
}
public typealias MediaKind = OpenEnum<KnownMediaKind>

public enum KnownMediaState: String, OpenStringRaw {
    case processing
    case ready
    case failed
}
public typealias MediaState = OpenEnum<KnownMediaState>

public enum KnownPushService: String, OpenStringRaw {
    case apns
    case fcm
    case onesignal
    case webpush
}
public typealias PushService = OpenEnum<KnownPushService>

public enum KnownGroupVisibility: String, OpenStringRaw {
    case `public` = "public"
    case closed
    case secret
}
public typealias GroupVisibility = OpenEnum<KnownGroupVisibility>

public enum KnownGroupJoinPolicy: String, OpenStringRaw {
    case open
    case approval
    case invite
}
public typealias GroupJoinPolicy = OpenEnum<KnownGroupJoinPolicy>

public enum KnownMemberStatus: String, OpenStringRaw {
    case active
    case pending
    case invited
    case banned
}
public typealias MemberStatus = OpenEnum<KnownMemberStatus>

public enum KnownEventRsvpStatus: String, OpenStringRaw {
    case going
    case maybe
}
public typealias EventRsvpStatus = OpenEnum<KnownEventRsvpStatus>

// MARK: - Client Configuration (GET /api/v1/configuration/client)

public struct ModuleInfo: Codable, Equatable, Identifiable, Sendable {
    public var id: String { name }
    public var name: String
    public var version: String

    public init(name: String, version: String) {
        self.name = name
        self.version = version
    }
}

public struct ClientConfiguration: Codable, Equatable, Sendable {
    public var revision: Int32
    public var server: String
    public var site: SiteSummary
    public var modules: [ModuleInfo]
    public var features: ClientFeatures
    public var types: [ClientTypeInfo]
    public var realtime: RealtimeConfig
    public var push: PushConfig
    public var signIn: SignInConfig
    public var minClient: [String: String]

    enum CodingKeys: String, CodingKey {
        case revision, server, site, modules, features, types, realtime, push
        case signIn = "sign_in"
        case minClient = "min_client"
    }

    public init(
        revision: Int32,
        server: String,
        site: SiteSummary,
        modules: [ModuleInfo],
        features: ClientFeatures,
        types: [ClientTypeInfo],
        realtime: RealtimeConfig,
        push: PushConfig,
        signIn: SignInConfig,
        minClient: [String: String]
    ) {
        self.revision = revision
        self.server = server
        self.site = site
        self.modules = modules
        self.features = features
        self.types = types
        self.realtime = realtime
        self.push = push
        self.signIn = signIn
        self.minClient = minClient
    }

    public static let bundledDefault = ClientConfiguration(
        revision: 0,
        server: "0.6.0",
        site: SiteSummary(name: "UNA", defaultLocale: "en"),
        modules: [
            ModuleInfo(name: "timeline", version: "0.6.0"),
            ModuleInfo(name: "posts", version: "0.6.0"),
            ModuleInfo(name: "profiles", version: "0.6.0"),
            ModuleInfo(name: "groups", version: "0.6.0"),
            ModuleInfo(name: "types", version: "0.6.0"),
        ],
        features: ClientFeatures(
            commentsEnabled: true,
            reactionsEnabled: true,
            uploadsEnabled: true,
            reportsEnabled: true,
            memberAgentsEnabled: false,
            inviteOnlySignup: false
        ),
        types: [],
        realtime: RealtimeConfig(
            path: "/api/v1/realtime",
            protocols: [1],
            limits: RealtimeLimits(
                maxFrameBytes: 524_288,
                maxHolds: 2_000,
                maxTopics: 16,
                listLimit: 200,
                maxCursorBytes: 4_096,
                pingSeconds: 30,
                maxConnectionsPerProfile: 8
            )
        ),
        push: PushConfig(providers: [], vapidPublicKey: nil),
        signIn: SignInConfig(password: true, registration: true, providers: []),
        minClient: [:]
    )
}

public struct SiteSummary: Codable, Equatable, Sendable {
    public var name: String
    public var defaultLocale: String

    enum CodingKeys: String, CodingKey {
        case name
        case defaultLocale = "default_locale"
    }

    public init(name: String, defaultLocale: String) {
        self.name = name
        self.defaultLocale = defaultLocale
    }
}

public struct ClientFeatures: Codable, Equatable, Sendable {
    public var commentsEnabled: Bool
    public var reactionsEnabled: Bool
    public var uploadsEnabled: Bool
    public var reportsEnabled: Bool
    public var memberAgentsEnabled: Bool
    public var inviteOnlySignup: Bool

    enum CodingKeys: String, CodingKey {
        case commentsEnabled = "comments_enabled"
        case reactionsEnabled = "reactions_enabled"
        case uploadsEnabled = "uploads_enabled"
        case reportsEnabled = "reports_enabled"
        case memberAgentsEnabled = "member_agents_enabled"
        case inviteOnlySignup = "invite_only_signup"
    }

    public init(
        commentsEnabled: Bool,
        reactionsEnabled: Bool,
        uploadsEnabled: Bool,
        reportsEnabled: Bool,
        memberAgentsEnabled: Bool,
        inviteOnlySignup: Bool
    ) {
        self.commentsEnabled = commentsEnabled
        self.reactionsEnabled = reactionsEnabled
        self.uploadsEnabled = uploadsEnabled
        self.reportsEnabled = reportsEnabled
        self.memberAgentsEnabled = memberAgentsEnabled
        self.inviteOnlySignup = inviteOnlySignup
    }
}

public struct ClientTypeInfo: Codable, Equatable, Identifiable, Sendable {
    public var id: String { typeKey }
    public var typeKey: String
    public var version: Int32
    public var labelEn: String
    public var labelRu: String
    public var pluralEn: String
    public var pluralRu: String
    public var icon: String?
    public var fieldCount: Int

    enum CodingKeys: String, CodingKey {
        case version, icon
        case typeKey = "type_key"
        case labelEn = "label_en"
        case labelRu = "label_ru"
        case pluralEn = "plural_en"
        case pluralRu = "plural_ru"
        case fieldCount = "field_count"
    }

    public init(
        typeKey: String,
        version: Int32,
        labelEn: String,
        labelRu: String,
        pluralEn: String,
        pluralRu: String,
        icon: String?,
        fieldCount: Int
    ) {
        self.typeKey = typeKey
        self.version = version
        self.labelEn = labelEn
        self.labelRu = labelRu
        self.pluralEn = pluralEn
        self.pluralRu = pluralRu
        self.icon = icon
        self.fieldCount = fieldCount
    }

    public func localizedLabel(locale: String = "en") -> String {
        locale.hasPrefix("ru") ? labelRu : labelEn
    }

    public func localizedPlural(locale: String = "en") -> String {
        locale.hasPrefix("ru") ? pluralRu : pluralEn
    }
}

public struct RealtimeConfig: Codable, Equatable, Sendable {
    public var path: String
    public var protocols: [Int]
    public var limits: RealtimeLimits

    public init(path: String, protocols: [Int], limits: RealtimeLimits) {
        self.path = path
        self.protocols = protocols
        self.limits = limits
    }
}

public struct RealtimeLimits: Codable, Equatable, Sendable {
    public var maxFrameBytes: Int
    public var maxHolds: Int
    public var maxTopics: Int
    public var listLimit: Int
    public var maxCursorBytes: Int
    public var pingSeconds: Int
    public var maxConnectionsPerProfile: Int

    enum CodingKeys: String, CodingKey {
        case maxFrameBytes = "max_frame_bytes"
        case maxHolds = "max_holds"
        case maxTopics = "max_topics"
        case listLimit = "list_limit"
        case maxCursorBytes = "max_cursor_bytes"
        case pingSeconds = "ping_seconds"
        case maxConnectionsPerProfile = "max_connections_per_profile"
    }

    public init(
        maxFrameBytes: Int,
        maxHolds: Int,
        maxTopics: Int,
        listLimit: Int,
        maxCursorBytes: Int,
        pingSeconds: Int,
        maxConnectionsPerProfile: Int
    ) {
        self.maxFrameBytes = maxFrameBytes
        self.maxHolds = maxHolds
        self.maxTopics = maxTopics
        self.listLimit = listLimit
        self.maxCursorBytes = maxCursorBytes
        self.pingSeconds = pingSeconds
        self.maxConnectionsPerProfile = maxConnectionsPerProfile
    }
}

public struct PushConfig: Codable, Equatable, Sendable {
    public var providers: [String]
    public var vapidPublicKey: String?

    enum CodingKeys: String, CodingKey {
        case providers
        case vapidPublicKey = "vapid_public_key"
    }

    public init(providers: [String], vapidPublicKey: String?) {
        self.providers = providers
        self.vapidPublicKey = vapidPublicKey
    }
}

public struct SignInConfig: Codable, Equatable, Sendable {
    public var password: Bool
    public var registration: Bool
    public var providers: [OAuthProviderInfo]

    public init(password: Bool = true, registration: Bool = true, providers: [OAuthProviderInfo] = []) {
        self.password = password
        self.registration = registration
        self.providers = providers
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.password = try container.decodeIfPresent(Bool.self, forKey: .password) ?? true
        self.registration = try container.decodeIfPresent(Bool.self, forKey: .registration) ?? true
        self.providers = try container.decodeIfPresent([OAuthProviderInfo].self, forKey: .providers) ?? []
    }
}

public struct OAuthProviderInfo: Codable, Equatable, Identifiable, Sendable {
    public var id: String { slug }
    public var slug: String
    public var name: String

    public init(slug: String, name: String) {
        self.slug = slug
        self.name = name
    }
}

// MARK: - Navigation & Layout (GET /api/v1/layout/navigation, /layout/resolve)

public struct Navigation: Codable, Equatable, Sendable {
    public var layout: NavigationLayout
    public var barItems: Int?
    public var bar: Menu?
    public var rail: Menu?
    public var account: Menu?

    enum CodingKeys: String, CodingKey {
        case layout, bar, rail, account
        case barItems = "bar_items"
    }

    public init(
        layout: NavigationLayout,
        barItems: Int? = nil,
        bar: Menu? = nil,
        rail: Menu? = nil,
        account: Menu? = nil
    ) {
        self.layout = layout
        self.barItems = barItems
        self.bar = bar
        self.rail = rail
        self.account = account
    }
}

public struct Menu: Codable, Equatable, Sendable {
    public var name: String?
    public var items: [MenuItem]

    public init(name: String? = nil, items: [MenuItem]) {
        self.name = name
        self.items = items
    }
}

public struct MenuItem: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var label: String
    public var labelKey: String?
    public var icon: String?
    public var target: MenuTarget?
    public var hiddenOn: [String]?
    public var count: Int?
    public var children: [MenuItem]?

    enum CodingKeys: String, CodingKey {
        case id, label, icon, target, count, children
        case labelKey = "label_key"
        case hiddenOn = "hidden_on"
    }

    public init(
        id: String,
        label: String,
        labelKey: String? = nil,
        icon: String? = nil,
        target: MenuTarget? = nil,
        hiddenOn: [String]? = nil,
        count: Int? = nil,
        children: [MenuItem]? = nil
    ) {
        self.id = id
        self.label = label
        self.labelKey = labelKey
        self.icon = icon
        self.target = target
        self.hiddenOn = hiddenOn
        self.count = count
        self.children = children
    }
}

public struct MenuTarget: Codable, Equatable, Sendable {
    public var type: MenuTargetType
    public var path: String?
    public var url: String?

    public init(type: MenuTargetType, path: String? = nil, url: String? = nil) {
        self.type = type
        self.path = path
        self.url = url
    }
}

public struct ResolvedPage: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var uri: String
    public var title: String
    public var titleKey: String?
    public var layout: String
    public var version: String?
    public var cells: [PageCell]

    enum CodingKeys: String, CodingKey {
        case id, uri, title, layout, version, cells
        case titleKey = "title_key"
    }

    public init(
        id: String,
        uri: String,
        title: String,
        titleKey: String? = nil,
        layout: String,
        version: String? = nil,
        cells: [PageCell]
    ) {
        self.id = id
        self.uri = uri
        self.title = title
        self.titleKey = titleKey
        self.layout = layout
        self.version = version
        self.cells = cells
    }

    public var displayTitle: String {
        if !title.isEmpty { return title }
        if let key = titleKey, !key.isEmpty {
            return key.split(separator: ".").last.map { String($0).replacingOccurrences(of: "_", with: " ").capitalized } ?? "Page"
        }
        return uri == "/" ? "Home" : uri
    }
}

public struct PageCell: Codable, Equatable, Identifiable, Sendable {
    public var id: String { name }
    public var name: String
    public var blocks: [ResolvedBlock]

    public init(name: String, blocks: [ResolvedBlock]) {
        self.name = name
        self.blocks = blocks
    }
}

public struct ResolvedBlock: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var kind: BlockKind
    public var title: String
    public var titleKey: String?
    public var description: String?
    public var descriptionKey: String?
    public var icon: String?
    public var endpoint: String?
    public var paged: Bool?
    public var data: JSONValue?
    public var error: String?

    enum CodingKeys: String, CodingKey {
        case id, kind, title, description, icon, endpoint, paged, data, error
        case titleKey = "title_key"
        case descriptionKey = "description_key"
    }

    public init(
        id: String,
        kind: BlockKind,
        title: String,
        titleKey: String? = nil,
        description: String? = nil,
        descriptionKey: String? = nil,
        icon: String? = nil,
        endpoint: String? = nil,
        paged: Bool? = nil,
        data: JSONValue? = nil,
        error: String? = nil
    ) {
        self.id = id
        self.kind = kind
        self.title = title
        self.titleKey = titleKey
        self.description = description
        self.descriptionKey = descriptionKey
        self.icon = icon
        self.endpoint = endpoint
        self.paged = paged
        self.data = data
        self.error = error
    }

    public var displayTitle: String {
        if !title.isEmpty { return title }
        if let key = titleKey, !key.isEmpty {
            return key.split(separator: ".").last.map { String($0).replacingOccurrences(of: "_", with: " ").capitalized } ?? kind.rawValue
        }
        return kind.rawValue
    }
}

// MARK: - Forms (GET /api/v1/forms/{name})

public struct FormSpec: Codable, Equatable, Identifiable, Sendable {
    public var id: String { name }
    public var name: String
    public var description: String?
    public var method: String
    public var action: String
    public var fields: [FormField]
    public var allowed: Bool
    public var values: [String: JSONValue]?

    public init(
        name: String,
        description: String? = nil,
        method: String,
        action: String,
        fields: [FormField],
        allowed: Bool = true,
        values: [String: JSONValue]? = nil
    ) {
        self.name = name
        self.description = description
        self.method = method
        self.action = action
        self.fields = fields
        self.allowed = allowed
        self.values = values
    }
}

public struct FormField: Codable, Equatable, Identifiable, Sendable {
    public var id: String { field }
    public var field: String
    public var widget: FormWidget
    public var options: [FormOption]?
    public var accept: String?
    public var labelKey: String?

    enum CodingKeys: String, CodingKey {
        case field, widget, options, accept
        case labelKey = "label_key"
    }

    public init(
        field: String,
        widget: FormWidget,
        options: [FormOption]? = nil,
        accept: String? = nil,
        labelKey: String? = nil
    ) {
        self.field = field
        self.widget = widget
        self.options = options
        self.accept = accept
        self.labelKey = labelKey
    }

    public var displayLabel: String {
        field.replacingOccurrences(of: "_", with: " ").capitalized
    }
}

public struct FormOption: Codable, Equatable, Identifiable, Sendable {
    public var id: String { value }
    public var value: String
    public var label: String?
    public var labelKey: String?

    enum CodingKeys: String, CodingKey {
        case value, label
        case labelKey = "label_key"
    }

    public init(value: String, label: String? = nil, labelKey: String? = nil) {
        self.value = value
        self.label = label
        self.labelKey = labelKey
    }

    public var displayLabel: String {
        label ?? value.replacingOccurrences(of: "_", with: " ").capitalized
    }
}

// MARK: - Runtime Content Types (/api/v1/types/{key})

public struct PublicTypeInfo: Codable, Equatable, Identifiable, Sendable {
    public var id: String { typeKey }
    public var typeKey: String
    public var version: Int32
    public var labelEn: String
    public var labelRu: String
    public var pluralEn: String
    public var pluralRu: String
    public var descriptionEn: String?
    public var descriptionRu: String?
    public var icon: String?
    public var fields: [TypeFieldSpec]

    enum CodingKeys: String, CodingKey {
        case version, icon, fields
        case typeKey = "type_key"
        case labelEn = "label_en"
        case labelRu = "label_ru"
        case pluralEn = "plural_en"
        case pluralRu = "plural_ru"
        case descriptionEn = "description_en"
        case descriptionRu = "description_ru"
    }

    public init(
        typeKey: String,
        version: Int32,
        labelEn: String,
        labelRu: String,
        pluralEn: String,
        pluralRu: String,
        descriptionEn: String? = nil,
        descriptionRu: String? = nil,
        icon: String? = nil,
        fields: [TypeFieldSpec]
    ) {
        self.typeKey = typeKey
        self.version = version
        self.labelEn = labelEn
        self.labelRu = labelRu
        self.pluralEn = pluralEn
        self.pluralRu = pluralRu
        self.descriptionEn = descriptionEn
        self.descriptionRu = descriptionRu
        self.icon = icon
        self.fields = fields
    }
}

public struct TypeFieldSpec: Codable, Equatable, Identifiable, Sendable {
    public var id: String { name }
    public var name: String
    public var labelEn: String
    public var labelRu: String
    public var kind: TypeFieldKind
    public var required: Bool
    public var slot: String?
    public var choices: [String]

    enum CodingKeys: String, CodingKey {
        case name, kind, required, slot, choices
        case labelEn = "label_en"
        case labelRu = "label_ru"
    }

    public init(
        name: String,
        labelEn: String,
        labelRu: String,
        kind: TypeFieldKind,
        required: Bool,
        slot: String? = nil,
        choices: [String] = []
    ) {
        self.name = name
        self.labelEn = labelEn
        self.labelRu = labelRu
        self.kind = kind
        self.required = required
        self.slot = slot
        self.choices = choices
    }
}

public struct TypeItemView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var typeKey: String
    public var title: String
    public var body: String?
    public var fields: [String: JSONValue]
    public var createdAt: String
    public var authorId: String?

    enum CodingKeys: String, CodingKey {
        case id, title, body, fields
        case typeKey = "type_key"
        case createdAt = "created_at"
        case authorId = "author_id"
    }

    public init(
        id: String,
        typeKey: String,
        title: String,
        body: String? = nil,
        fields: [String: JSONValue] = [:],
        createdAt: String,
        authorId: String? = nil
    ) {
        self.id = id
        self.typeKey = typeKey
        self.title = title
        self.body = body
        self.fields = fields
        self.createdAt = createdAt
        self.authorId = authorId
    }
}

public struct CreateTypeItemRequest: Codable, Equatable, Sendable {
    public var title: String
    public var body: String?
    public var fields: [String: JSONValue]

    public init(title: String, body: String? = nil, fields: [String: JSONValue] = [:]) {
        self.title = title
        self.body = body
        self.fields = fields
    }
}

// MARK: - Feeds & Keyset Pagination

public struct KeysetPage<Item: Codable & Equatable & Sendable>: Codable, Equatable, Sendable {
    public var items: [Item]
    public var nextCursor: String?

    enum CodingKeys: String, CodingKey {
        case items
        case nextCursor = "next_cursor"
    }

    public init(items: [Item], nextCursor: String? = nil) {
        self.items = items
        self.nextCursor = nextCursor
    }
}

public struct Activity: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var verb: ActivityVerb
    public var createdAt: String
    public var actor: ActivityActor?
    public var object: JSONValue?
    public var pinned: Bool
    public var promoted: Bool
    public var sticky: Bool
    public var version: String?

    enum CodingKeys: String, CodingKey {
        case id, verb, actor, object, pinned, promoted, sticky, version
        case createdAt = "created_at"
    }

    public init(
        id: String,
        verb: ActivityVerb,
        createdAt: String,
        actor: ActivityActor? = nil,
        object: JSONValue? = nil,
        pinned: Bool = false,
        promoted: Bool = false,
        sticky: Bool = false,
        version: String? = nil
    ) {
        self.id = id
        self.verb = verb
        self.createdAt = createdAt
        self.actor = actor
        self.object = object
        self.pinned = pinned
        self.promoted = promoted
        self.sticky = sticky
        self.version = version
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try container.decode(String.self, forKey: .id)
        self.verb = try container.decode(ActivityVerb.self, forKey: .verb)
        self.createdAt = try container.decode(String.self, forKey: .createdAt)
        self.actor = try container.decodeIfPresent(ActivityActor.self, forKey: .actor)
        self.object = try container.decodeIfPresent(JSONValue.self, forKey: .object)
        self.pinned = try container.decodeIfPresent(Bool.self, forKey: .pinned) ?? false
        self.promoted = try container.decodeIfPresent(Bool.self, forKey: .promoted) ?? false
        self.sticky = try container.decodeIfPresent(Bool.self, forKey: .sticky) ?? false
        self.version = try container.decodeIfPresent(String.self, forKey: .version)
    }

    public var cardTitle: String? {
        guard let map = object?.objectValue else { return nil }
        if let card = map["card"]?.objectValue,
           let title = card["title"]?.stringValue, !title.isEmpty
        {
            return title
        }
        if let title = map["title"]?.stringValue, !title.isEmpty {
            return title
        }
        return nil
    }

    public var cardBody: String? {
        guard let map = object?.objectValue else { return nil }
        if let card = map["card"]?.objectValue,
           let text = card["text"]?.stringValue, !text.isEmpty
        {
            return text
        }
        for key in ["text", "body", "excerpt"] {
            if let value = map[key]?.stringValue, !value.isEmpty {
                return value
            }
        }
        return nil
    }

    public var contentId: String {
        object?.objectValue?["id"]?.stringValue ?? id
    }

    public var objectKind: String? {
        object?.objectValue?["kind"]?.stringValue
    }

    public var viewerReactionKind: String? {
        object?.objectValue?["viewer"]?.objectValue?["reaction"]?.stringValue
    }

    public var statsSummary: (reactions: Int64, comments: Int64, reposts: Int64)? {
        guard let stats = object?.objectValue?["stats"]?.objectValue else { return nil }
        let reactions = stats["reactions"]?.intValue ?? 0
        let comments = stats["comments"]?.intValue ?? 0
        let reposts = stats["reposts"]?.intValue ?? 0
        return (reactions, comments, reposts)
    }

    public var summaryText: String {
        if let cardTitle, !cardTitle.isEmpty { return cardTitle }
        if let cardBody, !cardBody.isEmpty { return cardBody }
        return "\(actor?.displayName ?? "Member") \(verb.rawValue)"
    }

    public var mediaAttachments: [MediaView] {
        guard let mediaVal = object?.objectValue?["media"] else { return [] }
        return (try? mediaVal.decode([MediaView].self)) ?? []
    }
}

public struct ActivityActor: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String?
    public var displayNameRaw: String?
    public var handle: String?
    public var avatarUrl: String?
    public var avatar: String?

    enum CodingKeys: String, CodingKey {
        case id, name, handle, avatar
        case displayNameRaw = "display_name"
        case avatarUrl = "avatar_url"
    }

    public init(
        id: String,
        name: String? = nil,
        displayNameRaw: String? = nil,
        handle: String? = nil,
        avatarUrl: String? = nil,
        avatar: String? = nil
    ) {
        self.id = id
        self.name = name
        self.displayNameRaw = displayNameRaw
        self.handle = handle
        self.avatarUrl = avatarUrl
        self.avatar = avatar
    }

    public var displayName: String {
        if let displayNameRaw, !displayNameRaw.isEmpty { return displayNameRaw }
        if let name, !name.isEmpty { return name }
        if let handle, !handle.isEmpty { return "@\(handle)" }
        return "Member"
    }

    public var resolvedAvatarPath: String? {
        avatar ?? avatarUrl
    }
}

// MARK: - Realtime & Hot Mode Frames

public struct RealtimeFrame: Codable, Equatable, Sendable {
    public var type: RealtimeFrameType
    public var revision: Int32?
    public var reason: String?
    public var data: JSONValue?

    public init(
        type: RealtimeFrameType,
        revision: Int32? = nil,
        reason: String? = nil,
        data: JSONValue? = nil
    ) {
        self.type = type
        self.revision = revision
        self.reason = reason
        self.data = data
    }

    /// Reads revision from either top-level `revision` or enveloped `data.revision`.
    public var effectiveRevision: Int32? {
        if let revision { return revision }
        if let nested = data?.objectValue?["revision"]?.intValue {
            return Int32(nested)
        }
        return nil
    }

    /// Extracts sync cursor from a `sync` frame's `data.cursor`.
    public var syncCursor: String? {
        data?.objectValue?["cursor"]?.stringValue
    }

    /// Extracts unread notification badge count from a `sync` frame's `data.badges.notifications`.
    public var notificationBadgeCount: Int? {
        guard let count = data?.objectValue?["badges"]?.objectValue?["notifications"]?.intValue else {
            return nil
        }
        return Int(count)
    }

    /// Extracts unread messages badge count from a `sync` frame's `data.badges.messages`.
    public var messagesBadgeCount: Int? {
        guard let count = data?.objectValue?["badges"]?.objectValue?["messages"]?.intValue else {
            return nil
        }
        return Int(count)
    }

    /// Extracts conversation id from a `messages.*` realtime frame.
    public var conversationId: String? {
        data?.objectValue?["conversation_id"]?.stringValue
    }
}

// MARK: - Messenger / Direct Chat (/conversations/*)

public struct ConversationLastMessage: Codable, Equatable, Sendable {
    public var id: String
    public var authorId: String?
    public var text: String
    public var createdAt: String
    public var deleted: Bool

    enum CodingKeys: String, CodingKey {
        case id, text, deleted
        case authorId = "author_id"
        case createdAt = "created_at"
    }

    public init(id: String, authorId: String? = nil, text: String, createdAt: String, deleted: Bool = false) {
        self.id = id
        self.authorId = authorId
        self.text = text
        self.createdAt = createdAt
        self.deleted = deleted
    }
}

public struct ConversationView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var kind: ConversationKind
    public var title: String?
    public var members: [ProfileSummary]
    public var memberCount: Int64
    public var lastMessage: ConversationLastMessage?
    public var unread: Int64
    public var mentions: Int64
    public var createdAt: String
    public var updatedAt: String
    public var version: String?

    enum CodingKeys: String, CodingKey {
        case id, kind, title, members, unread, mentions, version
        case memberCount = "member_count"
        case lastMessage = "last_message"
        case createdAt = "created_at"
        case updatedAt = "updated_at"
    }

    public init(
        id: String,
        kind: ConversationKind = .known(.direct),
        title: String? = nil,
        members: [ProfileSummary] = [],
        memberCount: Int64 = 2,
        lastMessage: ConversationLastMessage? = nil,
        unread: Int64 = 0,
        mentions: Int64 = 0,
        createdAt: String,
        updatedAt: String,
        version: String? = nil
    ) {
        self.id = id
        self.kind = kind
        self.title = title
        self.members = members
        self.memberCount = memberCount
        self.lastMessage = lastMessage
        self.unread = unread
        self.mentions = mentions
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.version = version
    }

    public func displayTitle(viewerProfileId: String?) -> String {
        if let title, !title.isEmpty { return title }
        let others = members.filter { $0.id != viewerProfileId }
        if !others.isEmpty {
            return others.map(\.displayName).joined(separator: ", ")
        }
        return members.first?.displayName ?? "Conversation"
    }
}

public struct ChatMessageView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var conversationId: String
    public var author: ProfileSummary?
    public var bodyHtml: String
    public var text: String
    public var media: [MediaView]
    public var createdAt: String
    public var editedAt: String?
    public var deleted: Bool

    enum CodingKeys: String, CodingKey {
        case id, author, text, media, deleted
        case conversationId = "conversation_id"
        case bodyHtml = "body_html"
        case createdAt = "created_at"
        case editedAt = "edited_at"
    }

    public init(
        id: String,
        conversationId: String,
        author: ProfileSummary? = nil,
        bodyHtml: String = "",
        text: String,
        media: [MediaView] = [],
        createdAt: String,
        editedAt: String? = nil,
        deleted: Bool = false
    ) {
        self.id = id
        self.conversationId = conversationId
        self.author = author
        self.bodyHtml = bodyHtml
        self.text = text
        self.media = media
        self.createdAt = createdAt
        self.editedAt = editedAt
        self.deleted = deleted
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try container.decode(String.self, forKey: .id)
        self.conversationId = try container.decode(String.self, forKey: .conversationId)
        self.author = try container.decodeIfPresent(ProfileSummary.self, forKey: .author)
        self.bodyHtml = try container.decodeIfPresent(String.self, forKey: .bodyHtml) ?? ""
        self.text = try container.decodeIfPresent(String.self, forKey: .text) ?? ""
        self.media = try container.decodeIfPresent([MediaView].self, forKey: .media) ?? []
        self.createdAt = try container.decode(String.self, forKey: .createdAt)
        self.editedAt = try container.decodeIfPresent(String.self, forKey: .editedAt)
        self.deleted = try container.decodeIfPresent(Bool.self, forKey: .deleted) ?? false
    }
}

public struct StartConversationRequest: Codable, Equatable, Sendable {
    public var memberIds: [String]

    enum CodingKeys: String, CodingKey {
        case memberIds = "member_ids"
    }

    public init(memberIds: [String]) {
        self.memberIds = memberIds
    }
}

public struct SendMessageRequest: Codable, Equatable, Sendable {
    public var text: String?
    public var mediaIds: [String]?

    enum CodingKeys: String, CodingKey {
        case text
        case mediaIds = "media_ids"
    }

    public init(text: String? = nil, mediaIds: [String]? = nil) {
        self.text = text
        self.mediaIds = mediaIds
    }
}

public struct ConversationReadRequest: Codable, Equatable, Sendable {
    public var messageId: String

    enum CodingKeys: String, CodingKey {
        case messageId = "message_id"
    }

    public init(messageId: String) {
        self.messageId = messageId
    }
}

// MARK: - Profiles, Connections & Global Search

public struct ProfileSummary: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var kind: String?
    public var handle: String?
    public var displayNameRaw: String
    public var about: String?
    public var avatar: String?
    public var featured: Bool?

    enum CodingKeys: String, CodingKey {
        case id, kind, handle, about, avatar, featured
        case displayNameRaw = "display_name"
    }

    public init(
        id: String,
        kind: String? = "person",
        handle: String? = nil,
        displayName: String,
        about: String? = nil,
        avatar: String? = nil,
        featured: Bool? = false
    ) {
        self.id = id
        self.kind = kind
        self.handle = handle
        self.displayNameRaw = displayName
        self.about = about
        self.avatar = avatar
        self.featured = featured
    }

    public var displayName: String {
        if !displayNameRaw.isEmpty { return displayNameRaw }
        if let handle, !handle.isEmpty { return "@\(handle)" }
        return "Member"
    }
}

public struct ProfileRelation: Codable, Equatable, Sendable {
    public var following: Bool
    public var followedBy: Bool
    public var friends: Bool
    public var requestSent: Bool
    public var requestReceived: Bool
    public var blocking: Bool
    public var muting: Bool

    enum CodingKeys: String, CodingKey {
        case following, friends, blocking, muting
        case followedBy = "followed_by"
        case requestSent = "request_sent"
        case requestReceived = "request_received"
    }

    public init(
        following: Bool = false,
        followedBy: Bool = false,
        friends: Bool = false,
        requestSent: Bool = false,
        requestReceived: Bool = false,
        blocking: Bool = false,
        muting: Bool = false
    ) {
        self.following = following
        self.followedBy = followedBy
        self.friends = friends
        self.requestSent = requestSent
        self.requestReceived = requestReceived
        self.blocking = blocking
        self.muting = muting
    }
}

public struct ProfileConnections: Codable, Equatable, Sendable {
    public var followers: Int
    public var following: Int
    public var friends: Int
    public var canContact: Bool
    public var viewer: ProfileRelation?

    enum CodingKeys: String, CodingKey {
        case followers, following, friends, viewer
        case canContact = "can_contact"
    }

    public init(
        followers: Int = 0,
        following: Int = 0,
        friends: Int = 0,
        canContact: Bool = false,
        viewer: ProfileRelation? = nil
    ) {
        self.followers = followers
        self.following = following
        self.friends = friends
        self.canContact = canContact
        self.viewer = viewer
    }
}

public struct FriendResult: Codable, Equatable, Sendable {
    public var status: FriendStatus

    public init(status: FriendStatus) {
        self.status = status
    }
}

public struct SearchContentCard: Codable, Equatable, Sendable {
    public var title: String?
    public var text: String?

    public init(title: String? = nil, text: String? = nil) {
        self.title = title
        self.text = text
    }
}

public struct SearchContentHit: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var kind: String
    public var author: ProfileSummary?
    public var card: SearchContentCard?
    public var publishedAt: String?

    enum CodingKeys: String, CodingKey {
        case id, kind, author, card
        case publishedAt = "published_at"
    }

    public init(
        id: String,
        kind: String,
        author: ProfileSummary? = nil,
        card: SearchContentCard? = nil,
        publishedAt: String? = nil
    ) {
        self.id = id
        self.kind = kind
        self.author = author
        self.card = card
        self.publishedAt = publishedAt
    }

    public var displayTitle: String {
        if let t = card?.title, !t.isEmpty { return t }
        if let body = card?.text, !body.isEmpty { return body }
        return kind.replacingOccurrences(of: "_", with: " ").capitalized
    }
}

// MARK: - Groups, Events, Discussions & Profile Editing

public struct GroupViewerMembership: Codable, Equatable, Sendable {
    public var status: MemberStatus
    public var role: String
    public var canPost: Bool
    public var canEdit: Bool

    enum CodingKeys: String, CodingKey {
        case status, role
        case canPost = "can_post"
        case canEdit = "can_edit"
    }

    public init(status: MemberStatus, role: String = "member", canPost: Bool = true, canEdit: Bool = false) {
        self.status = status
        self.role = role
        self.canPost = canPost
        self.canEdit = canEdit
    }
}

public struct GroupView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var handle: String?
    public var displayName: String
    public var about: String
    public var visibility: GroupVisibility
    public var joinPolicy: GroupJoinPolicy
    public var memberCount: Int
    public var featured: Bool
    public var viewer: GroupViewerMembership?
    public var createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, handle, about, visibility, featured, viewer
        case displayName = "display_name"
        case joinPolicy = "join_policy"
        case memberCount = "member_count"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        handle: String? = nil,
        displayName: String,
        about: String = "",
        visibility: GroupVisibility = .known(.public),
        joinPolicy: GroupJoinPolicy = .known(.open),
        memberCount: Int = 0,
        featured: Bool = false,
        viewer: GroupViewerMembership? = nil,
        createdAt: String = ""
    ) {
        self.id = id
        self.handle = handle
        self.displayName = displayName
        self.about = about
        self.visibility = visibility
        self.joinPolicy = joinPolicy
        self.memberCount = memberCount
        self.featured = featured
        self.viewer = viewer
        self.createdAt = createdAt
    }
}

public struct JoinGroupRequest: Codable, Equatable, Sendable {
    public var token: String?

    public init(token: String? = nil) {
        self.token = token
    }
}

public struct JoinGroupResult: Codable, Equatable, Sendable {
    public var status: MemberStatus

    public init(status: MemberStatus) {
        self.status = status
    }
}

public struct EventViewerState: Codable, Equatable, Sendable {
    public var rsvp: EventRsvpStatus?
    public var favorited: Bool
    public var canComment: Bool

    enum CodingKeys: String, CodingKey {
        case rsvp, favorited
        case canComment = "can_comment"
    }

    public init(rsvp: EventRsvpStatus? = nil, favorited: Bool = false, canComment: Bool = true) {
        self.rsvp = rsvp
        self.favorited = favorited
        self.canComment = canComment
    }
}

public struct EventView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var title: String
    public var summary: String
    public var author: ProfileSummary?
    public var cover: MediaView?
    public var startsAt: String
    public var endsAt: String?
    public var allDay: Bool
    public var timezone: String
    public var location: String?
    public var onlineUrl: String?
    public var capacity: Int?
    public var goingCount: Int
    public var viewer: EventViewerState?

    enum CodingKeys: String, CodingKey {
        case id, title, summary, author, cover, timezone, location, capacity, viewer
        case startsAt = "starts_at"
        case endsAt = "ends_at"
        case allDay = "all_day"
        case onlineUrl = "online_url"
        case goingCount = "going_count"
    }

    public init(
        id: String,
        title: String,
        summary: String = "",
        author: ProfileSummary? = nil,
        cover: MediaView? = nil,
        startsAt: String,
        endsAt: String? = nil,
        allDay: Bool = false,
        timezone: String = "UTC",
        location: String? = nil,
        onlineUrl: String? = nil,
        capacity: Int? = nil,
        goingCount: Int = 0,
        viewer: EventViewerState? = nil
    ) {
        self.id = id
        self.title = title
        self.summary = summary
        self.author = author
        self.cover = cover
        self.startsAt = startsAt
        self.endsAt = endsAt
        self.allDay = allDay
        self.timezone = timezone
        self.location = location
        self.onlineUrl = onlineUrl
        self.capacity = capacity
        self.goingCount = goingCount
        self.viewer = viewer
    }
}

public struct EventRsvpRequest: Codable, Equatable, Sendable {
    public var status: EventRsvpStatus

    public init(status: EventRsvpStatus) {
        self.status = status
    }
}

public struct DiscussionStats: Codable, Equatable, Sendable {
    public var replies: Int
    public var reactions: Int
    public var views: Int64
    public var score: Int

    public init(replies: Int = 0, reactions: Int = 0, views: Int64 = 0, score: Int = 0) {
        self.replies = replies
        self.reactions = reactions
        self.views = views
        self.score = score
    }
}

public struct DiscussionView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var title: String
    public var excerpt: String
    public var bodyHtml: String?
    public var author: ProfileSummary?
    public var pinned: Bool
    public var locked: Bool
    public var resolved: Bool
    public var stats: DiscussionStats
    public var lastActivityAt: String
    public var createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, title, excerpt, author, pinned, locked, resolved, stats
        case bodyHtml = "body_html"
        case lastActivityAt = "last_activity_at"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        title: String,
        excerpt: String = "",
        bodyHtml: String? = nil,
        author: ProfileSummary? = nil,
        pinned: Bool = false,
        locked: Bool = false,
        resolved: Bool = false,
        stats: DiscussionStats = DiscussionStats(),
        lastActivityAt: String = "",
        createdAt: String = ""
    ) {
        self.id = id
        self.title = title
        self.excerpt = excerpt
        self.bodyHtml = bodyHtml
        self.author = author
        self.pinned = pinned
        self.locked = locked
        self.resolved = resolved
        self.stats = stats
        self.lastActivityAt = lastActivityAt
        self.createdAt = createdAt
    }
}

public struct NewDiscussionRequest: Codable, Equatable, Sendable {
    public var title: String
    public var bodyHtml: String
    public var audience: String?

    enum CodingKeys: String, CodingKey {
        case title, audience
        case bodyHtml = "body_html"
    }

    public init(title: String, bodyHtml: String, audience: String? = "public") {
        self.title = title
        self.bodyHtml = bodyHtml
        self.audience = audience
    }

    public static func fromPlainText(title: String, body: String, audience: String? = "public") -> NewDiscussionRequest {
        let escaped = body
            .replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\n", with: "<br>")
        return NewDiscussionRequest(title: title, bodyHtml: "<p>\(escaped)</p>", audience: audience)
    }
}

public struct UpdateProfileRequest: Codable, Equatable, Sendable {
    public var displayName: String?
    public var handle: String?
    public var about: String?

    enum CodingKeys: String, CodingKey {
        case handle, about
        case displayName = "display_name"
    }

    public init(displayName: String? = nil, handle: String? = nil, about: String? = nil) {
        self.displayName = displayName
        self.handle = handle
        self.about = about
    }
}

public struct UpdateAccountRequest: Codable, Equatable, Sendable {
    public var locale: String?

    public init(locale: String? = nil) {
        self.locale = locale
    }
}

// MARK: - Media Uploads & Push Device Registration

public struct MediaVariant: Codable, Equatable, Sendable {
    public var url: String
    public var width: Int32
    public var height: Int32

    public init(url: String, width: Int32, height: Int32) {
        self.url = url
        self.width = width
        self.height = height
    }
}

public struct MediaView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var kind: MediaKind
    public var mime: String
    public var size: Int64
    public var width: Int32?
    public var height: Int32?
    public var state: MediaState
    public var originalName: String
    public var durationMs: Int32?
    public var url: String
    public var downloadUrl: String
    public var variants: [String: MediaVariant]

    enum CodingKeys: String, CodingKey {
        case id, kind, mime, size, width, height, state, url, variants
        case originalName = "original_name"
        case durationMs = "duration_ms"
        case downloadUrl = "download_url"
    }

    public init(
        id: String,
        kind: MediaKind = .known(.image),
        mime: String = "image/jpeg",
        size: Int64 = 0,
        width: Int32? = nil,
        height: Int32? = nil,
        state: MediaState = .known(.ready),
        originalName: String = "upload.jpg",
        durationMs: Int32? = nil,
        url: String,
        downloadUrl: String? = nil,
        variants: [String: MediaVariant] = [:]
    ) {
        self.id = id
        self.kind = kind
        self.mime = mime
        self.size = size
        self.width = width
        self.height = height
        self.state = state
        self.originalName = originalName
        self.durationMs = durationMs
        self.url = url
        self.downloadUrl = downloadUrl ?? url
        self.variants = variants
    }

    public var isImage: Bool { kind == .known(.image) }
    public var isVideo: Bool { kind == .known(.video) }

    public var previewPath: String {
        if let v = variants["medium"]?.url ?? variants["large"]?.url ?? variants["thumb"]?.url ?? variants["poster"]?.url {
            return v
        }
        return url
    }

    public var fullPath: String {
        if isVideo, let mp4 = variants["mp4"]?.url {
            return mp4
        }
        return variants["large"]?.url ?? url
    }
}

public struct RegisterPushDeviceRequest: Codable, Equatable, Sendable {
    public var provider: PushService
    public var token: String
    public var app: String?
    public var locale: String?

    public init(provider: PushService, token: String, app: String? = nil, locale: String? = nil) {
        self.provider = provider
        self.token = token
        self.app = app
        self.locale = locale
    }
}

public struct PushDeviceView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var provider: PushService
    public var app: String?
    public var locale: String?
    public var createdAt: String
    public var lastUsedAt: String

    enum CodingKeys: String, CodingKey {
        case id, provider, app, locale
        case createdAt = "created_at"
        case lastUsedAt = "last_used_at"
    }

    public init(
        id: String,
        provider: PushService,
        app: String? = nil,
        locale: String? = nil,
        createdAt: String,
        lastUsedAt: String
    ) {
        self.id = id
        self.provider = provider
        self.app = app
        self.locale = locale
        self.createdAt = createdAt
        self.lastUsedAt = lastUsedAt
    }
}

// MARK: - Feed Composer, Reactions, Comments & Notifications

public struct NewFeedPostRequest: Codable, Equatable, Sendable {
    public var bodyHtml: String?
    public var mediaIds: [String]?
    public var audience: String?

    enum CodingKeys: String, CodingKey {
        case audience
        case bodyHtml = "body_html"
        case mediaIds = "media_ids"
    }

    public init(bodyHtml: String? = nil, mediaIds: [String]? = nil, audience: String? = "public") {
        self.bodyHtml = bodyHtml
        self.mediaIds = mediaIds
        self.audience = audience
    }

    public static func fromPlainText(
        _ text: String?,
        mediaIds: [String]? = nil,
        audience: String? = "public"
    ) -> NewFeedPostRequest {
        let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let html: String?
        if trimmed.isEmpty {
            html = nil
        } else {
            let escaped = trimmed
                .replacingOccurrences(of: "&", with: "&amp;")
                .replacingOccurrences(of: "<", with: "&lt;")
                .replacingOccurrences(of: ">", with: "&gt;")
                .replacingOccurrences(of: "\n", with: "<br>")
            html = "<p>\(escaped)</p>"
        }
        let ids = (mediaIds?.isEmpty == false) ? mediaIds : nil
        return NewFeedPostRequest(bodyHtml: html, mediaIds: ids, audience: audience)
    }
}

public struct ReactRequest: Codable, Equatable, Sendable {
    public var kind: String

    public init(kind: String = "like") {
        self.kind = kind
    }
}

public struct NewCommentRequest: Codable, Equatable, Sendable {
    public var body: String
    public var parentId: String?

    enum CodingKeys: String, CodingKey {
        case body
        case parentId = "parent_id"
    }

    public init(body: String, parentId: String? = nil) {
        self.body = body
        self.parentId = parentId
    }
}

public struct CommentView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var targetId: String
    public var parentId: String?
    public var depth: Int
    public var author: ActivityActor?
    public var body: String
    public var replies: Int
    public var pinned: Bool
    public var createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, depth, author, body, replies, pinned
        case targetId = "target_id"
        case parentId = "parent_id"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        targetId: String,
        parentId: String? = nil,
        depth: Int = 0,
        author: ActivityActor? = nil,
        body: String,
        replies: Int = 0,
        pinned: Bool = false,
        createdAt: String
    ) {
        self.id = id
        self.targetId = targetId
        self.parentId = parentId
        self.depth = depth
        self.author = author
        self.body = body
        self.replies = replies
        self.pinned = pinned
        self.createdAt = createdAt
    }
}

public struct NotificationItemRef: Codable, Equatable, Sendable {
    public var id: String
    public var kind: String
    public var path: String?
    public var title: String?

    public init(id: String, kind: String, path: String? = nil, title: String? = nil) {
        self.id = id
        self.kind = kind
        self.path = path
        self.title = title
    }
}

public struct NotificationView: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var kind: NotificationKind
    public var actor: ActivityActor?
    public var actors: Int
    public var objectId: String?
    public var item: NotificationItemRef?
    public var read: Bool
    public var createdAt: String
    public var updatedAt: String

    enum CodingKeys: String, CodingKey {
        case id, kind, actor, actors, item, read
        case objectId = "object_id"
        case createdAt = "created_at"
        case updatedAt = "updated_at"
    }

    public init(
        id: String,
        kind: NotificationKind,
        actor: ActivityActor? = nil,
        actors: Int = 1,
        objectId: String? = nil,
        item: NotificationItemRef? = nil,
        read: Bool = false,
        createdAt: String,
        updatedAt: String
    ) {
        self.id = id
        self.kind = kind
        self.actor = actor
        self.actors = actors
        self.objectId = objectId
        self.item = item
        self.read = read
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }

    public var actionSummary: String {
        let who = actor?.displayName ?? "Someone"
        let extra = actors > 1 ? " and \(actors - 1) other\(actors == 2 ? "" : "s")" : ""
        let verb: String
        switch kind {
        case .known(.socialComment): verb = "commented on your post"
        case .known(.socialReply): verb = "replied to your comment"
        case .known(.socialReacted): verb = "reacted to your post"
        case .known(.socialMentioned): verb = "mentioned you"
        case .known(.timelineReposted): verb = "reposted your post"
        case .known(.graphFollowed): verb = "followed you"
        case .known(.graphBefriended): verb = "became friends with you"
        case .known(.graphFriendRequested): verb = "sent you a friend request"
        case .known(.groupsInvited): verb = "invited you to a group"
        case .known(.groupsApproved): verb = "approved your group request"
        case .known(.groupsJoinRequested): verb = "requested to join your group"
        case .known(.discussionsReply): verb = "replied to your discussion"
        case .known(.invitesJoined): verb = "joined via your invite"
        case .unknown(let raw): verb = raw.replacingOccurrences(of: ".", with: " ")
        }
        return "\(who)\(extra) \(verb)"
    }
}

public struct UnreadCountResponse: Codable, Equatable, Sendable {
    public var unread: Int64

    public init(unread: Int64) {
        self.unread = unread
    }
}

public struct MarkNotificationsReadRequest: Codable, Equatable, Sendable {
    public var ids: [String]?

    public init(ids: [String]? = nil) {
        self.ids = ids
    }
}

// MARK: - Operator Console (Governed Agent Approvals)

public struct AgentApprovalInfo: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var toolName: String
    public var summary: String
    public var digest: String
    public var status: ApprovalStatus
    public var createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, summary, digest, status
        case toolName = "tool_name"
        case createdAt = "created_at"
    }

    public init(
        id: String,
        toolName: String,
        summary: String,
        digest: String,
        status: ApprovalStatus,
        createdAt: String
    ) {
        self.id = id
        self.toolName = toolName
        self.summary = summary
        self.digest = digest
        self.status = status
        self.createdAt = createdAt
    }
}

public struct AgentApprovalDecisionRequest: Codable, Equatable, Sendable {
    public var approve: Bool
    public var digest: String
    public var note: String?

    public init(approve: Bool, digest: String, note: String? = nil) {
        self.approve = approve
        self.digest = digest
        self.note = note
    }
}

// MARK: - Authentication & Viewer Session (/auth/login, /me, /auth/logout)

public enum KnownLoginStatus: String, OpenStringRaw {
    case signedIn = "signed_in"
    case twoFactorRequired = "two_factor_required"
}
public typealias LoginStatus = OpenEnum<KnownLoginStatus>

public struct LoginResult: Codable, Equatable, Sendable {
    public var status: LoginStatus
    public var session: SessionInfo?
    public var challenge: String?

    public init(status: LoginStatus, session: SessionInfo? = nil, challenge: String? = nil) {
        self.status = status
        self.session = session
        self.challenge = challenge
    }
}

public struct TwoFactorVerifyRequest: Codable, Equatable, Sendable {
    public var challenge: String
    public var code: String

    public init(challenge: String, code: String) {
        self.challenge = challenge
        self.code = code
    }
}

public struct SessionInfo: Codable, Equatable, Sendable {
    public var sessionId: String
    public var expiresAt: String
    public var csrfToken: String?
    public var token: String?

    enum CodingKeys: String, CodingKey {
        case token
        case sessionId = "session_id"
        case expiresAt = "expires_at"
        case csrfToken = "csrf_token"
    }

    public init(sessionId: String, expiresAt: String, csrfToken: String? = nil, token: String? = nil) {
        self.sessionId = sessionId
        self.expiresAt = expiresAt
        self.csrfToken = csrfToken
        self.token = token
    }
}

public struct ViewerMe: Codable, Equatable, Sendable {
    public var account: ViewerAccount
    public var activeProfileId: String?
    public var profiles: [ViewerProfile]
    public var studioRoles: [String]
    public var permissions: [String]

    enum CodingKeys: String, CodingKey {
        case account, profiles, permissions
        case activeProfileId = "active_profile_id"
        case studioRoles = "studio_roles"
    }

    public init(
        account: ViewerAccount,
        activeProfileId: String? = nil,
        profiles: [ViewerProfile] = [],
        studioRoles: [String] = [],
        permissions: [String] = []
    ) {
        self.account = account
        self.activeProfileId = activeProfileId
        self.profiles = profiles
        self.studioRoles = studioRoles
        self.permissions = permissions
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.account = try container.decode(ViewerAccount.self, forKey: .account)
        self.activeProfileId = try container.decodeIfPresent(String.self, forKey: .activeProfileId)
        self.profiles = try container.decodeIfPresent([ViewerProfile].self, forKey: .profiles) ?? []
        self.studioRoles = try container.decodeIfPresent([String].self, forKey: .studioRoles) ?? []
        self.permissions = try container.decodeIfPresent([String].self, forKey: .permissions) ?? []
    }

    public var activeProfile: ViewerProfile? {
        if let id = activeProfileId, let match = profiles.first(where: { $0.id == id }) {
            return match
        }
        return profiles.first
    }

    public var displayName: String {
        activeProfile?.displayName ?? account.email
    }
}

public struct ViewerAccount: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var email: String
    public var emailVerified: Bool
    public var locale: String

    enum CodingKeys: String, CodingKey {
        case id, email, locale
        case emailVerified = "email_verified"
    }

    public init(id: String, email: String, emailVerified: Bool = true, locale: String = "en") {
        self.id = id
        self.email = email
        self.emailVerified = emailVerified
        self.locale = locale
    }
}

public struct ViewerProfile: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var displayName: String
    public var handle: String?
    public var avatar: String?

    enum CodingKeys: String, CodingKey {
        case id, handle, avatar
        case displayName = "display_name"
    }

    public init(id: String, displayName: String, handle: String? = nil, avatar: String? = nil) {
        self.id = id
        self.displayName = displayName
        self.handle = handle
        self.avatar = avatar
    }
}

// MARK: - RFC 9457 Problem Document

public struct ProblemDocument: Codable, Equatable, Error, Sendable {
    public var type: String?
    public var title: String?
    public var status: Int?
    public var code: String
    public var detail: String?

    public init(type: String? = nil, title: String? = nil, status: Int? = nil, code: String, detail: String? = nil) {
        self.type = type
        self.title = title
        self.status = status
        self.code = code
        self.detail = detail
    }
}
