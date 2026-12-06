package io.unacms.unars

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.unacms.unacore.Activity
import io.unacms.unacore.AgentApprovalDecisionRequest
import io.unacms.unacore.AgentApprovalInfo
import io.unacms.unacore.AppConfigStore
import io.unacms.unacore.ClientConfiguration
import io.unacms.unacore.ConfigSource
import io.unacms.unacore.CreateTypeItemRequest
import io.unacms.unacore.FixturePlatform
import io.unacms.unacore.FormSpec
import io.unacms.unacore.HttpTransport
import io.unacms.unacore.InMemorySyncStore
import io.unacms.unacore.KnownLoginStatus
import io.unacms.unacore.KnownRealtimeFrameType
import io.unacms.unacore.LoginResult
import io.unacms.unacore.Navigation
import io.unacms.unacore.OfflineSyncStore
import io.unacms.unacore.OpenEnum
import io.unacms.unacore.ProblemDocument
import io.unacms.unacore.PublicTypeInfo
import io.unacms.unacore.RealtimeFrame
import io.unacms.unacore.ResolvedPage
import io.unacms.unacore.TokenStore
import io.unacms.unacore.TypeItemView
import io.unacms.unacore.UnaApiClient
import io.unacms.unacore.UnaApiException
import io.unacms.unacore.UnaJson
import io.unacms.unacore.UrlConnectionTransport
import io.unacms.unacore.ViewerMe
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonElement
import java.io.File
import java.util.UUID

class SharedPrefsTokenStore(context: Context) : TokenStore {
    private val prefs = context.getSharedPreferences("una_rs_auth", Context.MODE_PRIVATE)

    override suspend fun accessToken(): String? = prefs.getString("bearer_token", null)

    override suspend fun saveAccessToken(token: String?) {
        prefs.edit().apply {
            if (token.isNullOrEmpty()) remove("bearer_token") else putString("bearer_token", token)
        }.apply()
    }
}

class AppSessionState(
    context: Context,
    initialServerUrl: String? = null,
    initialFixtureMode: Boolean? = null,
    private val syncStore: OfflineSyncStore = InMemorySyncStore(),
) {
    private val prefs = context.getSharedPreferences("una_rs_settings", Context.MODE_PRIVATE)
    private val tokenStore: TokenStore = SharedPrefsTokenStore(context)
    private val fixturePlatform = FixturePlatform()
    private val cacheFile = File(context.cacheDir, "UnaRS/client-config.json")

    var serverUrl by mutableStateOf(
        initialServerUrl
            ?: prefs.getString("server_url", null)
            ?: DEFAULT_EMULATOR_URL
    )
        private set

    var useFixtureMode by mutableStateOf(
        initialFixtureMode ?: prefs.getBoolean("use_fixture", false)
    )
        private set

    var config by mutableStateOf(ClientConfiguration.BundledDefault)
        private set
    var configSource by mutableStateOf(ConfigSource.Bundled)
        private set
    var configETag by mutableStateOf<String?>(null)
        private set
    var currentUser by mutableStateOf<ViewerMe?>(null)
        private set
    var navigation by mutableStateOf<Navigation?>(null)
        private set
    var homePage by mutableStateOf<ResolvedPage?>(null)
        private set
    var feed by mutableStateOf<List<Activity>>(emptyList())
        private set
    var pendingApprovals by mutableStateOf<List<AgentApprovalInfo>>(emptyList())
        private set
    var pendingWritesCount by mutableIntStateOf(0)
        private set
    var isLoading by mutableStateOf(false)
        private set
    var lastError by mutableStateOf<String?>(null)
        private set
    var showOperatorConsole by mutableStateOf(false)

    private var apiClient: UnaApiClient = buildClient(serverUrl, useFixtureMode)
    private var configStore: AppConfigStore = buildConfigStore(apiClient, useFixtureMode)

    init {
        if (initialServerUrl != null) {
            prefs.edit().putString("server_url", initialServerUrl).apply()
        }
        if (initialFixtureMode != null) {
            prefs.edit().putBoolean("use_fixture", initialFixtureMode).apply()
        }
    }

    private fun buildClient(url: String, fixture: Boolean): UnaApiClient {
        val transport: HttpTransport = if (fixture) fixturePlatform else UrlConnectionTransport()
        return UnaApiClient(baseUrl = url, transport = transport, tokenStore = tokenStore)
    }

    private fun buildConfigStore(client: UnaApiClient, fixture: Boolean): AppConfigStore =
        AppConfigStore(client = client, cacheFile = if (fixture) null else cacheFile)

    suspend fun reconfigure(newUrl: String, fixture: Boolean) {
        serverUrl = newUrl.trim()
        useFixtureMode = fixture
        prefs.edit()
            .putString("server_url", serverUrl)
            .putBoolean("use_fixture", fixture)
            .apply()
        apiClient = buildClient(serverUrl, fixture)
        configStore = buildConfigStore(apiClient, fixture)
        bootstrap()
    }

    suspend fun bootstrap() {
        isLoading = true
        lastError = null
        try {
            syncFromStore()
            try {
                configStore.refresh()
                syncFromStore()
            } catch (e: Exception) {
                lastError = e.message ?: "Unable to connect to server."
            }
            refreshContent()
        } finally {
            isLoading = false
        }
    }

    suspend fun forceHotModeRefresh() {
        isLoading = true
        lastError = null
        try {
            try {
                configStore.refresh(force = true)
                syncFromStore()
            } catch (e: Exception) {
                lastError = e.message ?: "Refresh failed."
            }
            refreshContent()
        } finally {
            isLoading = false
        }
    }

    suspend fun retryIfNeededOnResume() {
        if (configSource == ConfigSource.Bundled || lastError != null || feed.isEmpty()) {
            bootstrap()
        }
    }

    suspend fun refreshContent() = coroutineScope {
        val token = tokenStore.accessToken()
        currentUser = if (!token.isNullOrEmpty()) {
            runCatching { apiClient.fetchMe() }.getOrNull()
        } else {
            null
        }

        val navDeferred = async { runCatching { apiClient.fetchNavigation() }.getOrNull() }
        val pageDeferred = async { runCatching { apiClient.resolvePage("/") }.getOrNull() }
        val approvalsDeferred = async { runCatching { apiClient.fetchPendingApprovals() }.getOrNull() }
        val feedDeferred = async {
            if (currentUser != null) {
                val home = runCatching { apiClient.fetchHomeFeed(limit = 20) }.getOrNull()
                if (home != null && home.items.isNotEmpty()) home
                else runCatching { apiClient.fetchPublicFeed(limit = 20) }.getOrNull()
            } else {
                runCatching { apiClient.fetchPublicFeed(limit = 20) }.getOrNull()
            }
        }

        navigation = navDeferred.await()
        homePage = pageDeferred.await()
        feedDeferred.await()?.let { page ->
            feed = page.items
            runCatching {
                syncStore.keep("public_feed", UnaJson.encodeToString(page.items), fresh = true)
            }
        }
        approvalsDeferred.await()?.let { page ->
            pendingApprovals = page.items
        }
        pendingWritesCount = runCatching { syncStore.pendingWrites().size }.getOrDefault(0)
    }

    suspend fun fetchPublicType(key: String): PublicTypeInfo = apiClient.fetchPublicType(key)

    suspend fun fetchTypeItems(key: String): List<TypeItemView> = apiClient.fetchTypeItems(key).items

    suspend fun createTypeItem(key: String, request: CreateTypeItemRequest): TypeItemView {
        val keyId = UUID.randomUUID().toString()
        return try {
            apiClient.createTypeItem(key, request, idempotencyKey = keyId)
        } catch (e: Exception) {
            runCatching {
                syncStore.enqueueWrite(
                    method = "POST",
                    path = "/api/v1/types/$key/items",
                    body = UnaJson.encodeToString(request),
                    key = keyId,
                )
                pendingWritesCount = syncStore.pendingWrites().size
            }
            throw e
        }
    }

    suspend fun submitForm(spec: FormSpec, values: Map<String, JsonElement>) {
        val response = apiClient.submitForm(spec.method, spec.action, values)
        if (spec.action.endsWith("/auth/login") || spec.action.endsWith("/auth/register")) {
            val result = UnaJson.decodeFromString(LoginResult.serializer(), response.bodyText())
            when (val status = result.status) {
                is OpenEnum.Known -> when (status.value) {
                    KnownLoginStatus.SignedIn -> {
                        val token = result.session?.token
                        if (token.isNullOrEmpty()) {
                            throw UnaApiException.DecodingFailed("Server did not return a native session token.")
                        }
                        tokenStore.saveAccessToken(token)
                        forceHotModeRefresh()
                    }
                    KnownLoginStatus.TwoFactorRequired -> {
                        throw UnaApiException.Problem(
                            ProblemDocument(
                                status = 200,
                                code = "two_factor_required",
                                detail = "Two-factor verification is required for this account.",
                            )
                        )
                    }
                }
                is OpenEnum.Unknown -> {
                    throw UnaApiException.Problem(
                        ProblemDocument(status = 200, code = status.raw, detail = "Sign-in returned status: ${status.raw}")
                    )
                }
            }
        }
    }

    suspend fun signOut() {
        runCatching { apiClient.logout() }
        tokenStore.saveAccessToken(null)
        currentUser = null
        pendingApprovals = emptyList()
        forceHotModeRefresh()
    }

    suspend fun decideApproval(approval: AgentApprovalInfo, approve: Boolean) {
        lastError = null
        try {
            apiClient.decideApproval(
                id = approval.id,
                decision = AgentApprovalDecisionRequest(approve = approve, digest = approval.digest),
            )
            configStore.handleRealtimeFrame(
                RealtimeFrame(
                    type = OpenEnum.Known(KnownRealtimeFrameType.ConfigChanged),
                    revision = config.revision + 1,
                    reason = "approval_decided",
                )
            )
            syncFromStore()
            refreshContent()
        } catch (e: Exception) {
            lastError = e.message ?: "Approval decision failed."
        }
    }

    private suspend fun syncFromStore() {
        config = configStore.configuration()
        configSource = configStore.source()
        configETag = configStore.etag()
    }

    companion object {
        const val DEFAULT_EMULATOR_URL = "http://10.0.2.2:8090"
    }
}
