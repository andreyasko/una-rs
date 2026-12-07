package io.unacms.unars

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import io.unacms.unacore.KnownRealtimeFrameType
import io.unacms.unacore.OfflineSyncStore
import io.unacms.unacore.OpenEnum
import io.unacms.unacore.PendingSyncWrite
import io.unacms.unacore.RealtimeFrame
import io.unacms.unacore.UnaJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * Real Android SQLite (WAL-mode) [OfflineSyncStore] persisting sync cursors,
 * cached entity lists, viewer docs, and offline outbox writes across cold app restarts.
 */
class SqliteSyncStore(
    context: Context,
    dbName: String = "una_sync_store.db",
    private val maxListItems: Int = 200,
) : OfflineSyncStore {
    override val storageEngineName: String = "Android SQLite (WAL)"

    private val cap = maxListItems.coerceAtLeast(10)
    private val helper = object : SQLiteOpenHelper(context.applicationContext, dbName, null, 1) {
        override fun onConfigure(db: SQLiteDatabase) {
            super.onConfigure(db)
            db.enableWriteAheadLogging()
        }

        override fun onCreate(db: SQLiteDatabase) {
            db.execSQL("CREATE TABLE sync_meta (k TEXT PRIMARY KEY, v TEXT)")
            db.execSQL("CREATE TABLE sync_docs (name TEXT PRIMARY KEY, json TEXT NOT NULL)")
            db.execSQL("CREATE TABLE sync_lists (name TEXT PRIMARY KEY, json TEXT NOT NULL)")
            db.execSQL(
                """
                CREATE TABLE sync_outbox (
                    seq INTEGER PRIMARY KEY AUTOINCREMENT,
                    idem_key TEXT NOT NULL,
                    method TEXT NOT NULL,
                    path TEXT NOT NULL,
                    body TEXT,
                    state TEXT NOT NULL,
                    attempts INTEGER NOT NULL,
                    error TEXT
                )
                """.trimIndent()
            )
        }

        override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit
    }

    override suspend fun cursor(): String? = withContext(Dispatchers.IO) {
        helper.readableDatabase.query("sync_meta", arrayOf("v"), "k = ?", arrayOf("cursor"), null, null, null).use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getString(0) else null
        }
    }

    override suspend fun setCursor(cursor: String?) = withContext(Dispatchers.IO) {
        val db = helper.writableDatabase
        if (cursor == null) {
            db.delete("sync_meta", "k = ?", arrayOf("cursor"))
        } else {
            val cv = ContentValues().apply {
                put("k", "cursor")
                put("v", cursor)
            }
            db.insertWithOnConflict("sync_meta", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
        }
        Unit
    }

    override suspend fun keep(list: String, entitiesJson: String, fresh: Boolean): Int = withContext(Dispatchers.IO) {
        val incoming = UnaJson.decodeFromString(JsonArray.serializer(), entitiesJson)
        val db = helper.writableDatabase
        val merged = if (fresh) {
            incoming.take(cap)
        } else {
            val existingJson = db.query("sync_lists", arrayOf("json"), "name = ?", arrayOf(list), null, null, null).use { c ->
                if (c.moveToFirst()) c.getString(0) else "[]"
            }
            val existing = runCatching { UnaJson.decodeFromString(JsonArray.serializer(), existingJson) }.getOrDefault(JsonArray(emptyList()))
            (existing + incoming).take(cap)
        }
        val cv = ContentValues().apply {
            put("name", list)
            put("json", UnaJson.encodeToString(JsonArray(merged)))
        }
        db.insertWithOnConflict("sync_lists", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
        merged.size
    }

    override suspend fun list(name: String, limit: Int): String = withContext(Dispatchers.IO) {
        val raw = helper.readableDatabase.query("sync_lists", arrayOf("json"), "name = ?", arrayOf(name), null, null, null).use { c ->
            if (c.moveToFirst()) c.getString(0) else "[]"
        }
        val items = runCatching { UnaJson.decodeFromString(JsonArray.serializer(), raw) }.getOrDefault(JsonArray(emptyList()))
        UnaJson.encodeToString(JsonArray(items.take(limit)))
    }

    override suspend fun putDoc(name: String, json: String) = withContext(Dispatchers.IO) {
        val cv = ContentValues().apply {
            put("name", name)
            put("json", json)
        }
        helper.writableDatabase.insertWithOnConflict("sync_docs", null, cv, SQLiteDatabase.CONFLICT_REPLACE)
        Unit
    }

    override suspend fun doc(name: String): String? = withContext(Dispatchers.IO) {
        helper.readableDatabase.query("sync_docs", arrayOf("json"), "name = ?", arrayOf(name), null, null, null).use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getString(0) else null
        }
    }

    override suspend fun deleteDoc(name: String) = withContext(Dispatchers.IO) {
        helper.writableDatabase.delete("sync_docs", "name = ?", arrayOf(name))
        Unit
    }

    override suspend fun applyWith(answerJson: String, toldJson: String, writeCursor: Boolean): String {
        val parsed = runCatching { UnaJson.parseToJsonElement(answerJson) as? JsonObject }.getOrNull()
        val next = (parsed?.get("cursor") as? JsonPrimitive)?.contentOrNull
        if (writeCursor && next != null) {
            setCursor(next)
        }
        return """{"applied":true}"""
    }

    override suspend fun applyFrame(frameJson: String): String? {
        val parsed = runCatching { UnaJson.decodeFromString(RealtimeFrame.serializer(), frameJson) }.getOrNull()
        if (parsed?.type == OpenEnum.Known(KnownRealtimeFrameType.SyncHint)) {
            return null
        }
        return frameJson
    }

    override suspend fun enqueueWrite(method: String, path: String, body: String?, key: String): PendingSyncWrite =
        withContext(Dispatchers.IO) {
            val cv = ContentValues().apply {
                put("idem_key", key)
                put("method", method)
                put("path", path)
                put("body", body)
                put("state", "pending")
                put("attempts", 0)
                putNull("error")
            }
            val seq = helper.writableDatabase.insert("sync_outbox", null, cv)
            PendingSyncWrite(seq = seq, key = key, method = method, path = path, body = body)
        }

    override suspend fun pendingWrites(): List<PendingSyncWrite> = withContext(Dispatchers.IO) {
        val rows = mutableListOf<PendingSyncWrite>()
        helper.readableDatabase.query(
            "sync_outbox",
            arrayOf("seq", "idem_key", "method", "path", "body", "state", "attempts", "error"),
            null,
            null,
            null,
            null,
            "seq ASC",
        ).use { c ->
            while (c.moveToNext()) {
                rows.add(
                    PendingSyncWrite(
                        seq = c.getLong(0),
                        key = c.getString(1),
                        method = c.getString(2),
                        path = c.getString(3),
                        body = if (c.isNull(4)) null else c.getString(4),
                        state = c.getString(5),
                        attempts = c.getInt(6),
                        error = if (c.isNull(7)) null else c.getString(7),
                    )
                )
            }
        }
        rows
    }

    override suspend fun settleWrite(seq: Long, status: Int) = withContext(Dispatchers.IO) {
        val db = helper.writableDatabase
        if (status in 200..299) {
            db.delete("sync_outbox", "seq = ?", arrayOf(seq.toString()))
        } else {
            val nextState = if (status >= 500) "retry" else "failed"
            db.execSQL(
                "UPDATE sync_outbox SET attempts = attempts + 1, state = ?, error = ? WHERE seq = ?",
                arrayOf<Any>(nextState, "HTTP $status", seq),
            )
        }
        Unit
    }

    override suspend fun prune(): Long = withContext(Dispatchers.IO) {
        helper.writableDatabase.delete("sync_outbox", "state = ?", arrayOf("failed")).toLong()
    }

    override suspend fun clearAll() = withContext(Dispatchers.IO) {
        val db = helper.writableDatabase
        db.delete("sync_meta", null, null)
        db.delete("sync_docs", null, null)
        db.delete("sync_lists", null, null)
        db.delete("sync_outbox", null, null)
        Unit
    }
}
