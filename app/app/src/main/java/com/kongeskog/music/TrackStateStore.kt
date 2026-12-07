package com.kongeskog.music

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import android.os.Environment
import org.json.JSONObject
import java.io.File

data class TrackState(
    val path: String,
    val positionMs: Long = 0L,
    val isListened: Boolean = false,
    val titleOverride: String? = null,
    val artistOverride: String? = null,
    val lastPlayedAt: Long = 0L,
    val publishedAtSec: Long? = null,
    val publishedYearOnly: Boolean = false,
    val fileMtimeMs: Long = 0L,
)

/**
 * Local SQLite store remembering playback position, listened state, custom
 * title/artist edits, and cached embedded publication dates per canonical audio file path.
 *
 * Mirrors a lightweight JSON snapshot to `/storage/emulated/0/Music/.kompakt-music-state.json`
 * so desktop tools like Ferry can display listened / in-progress status.
 */
class TrackStateStore(context: Context) :
    SQLiteOpenHelper(context.applicationContext, "track_state.db", null, 2) {

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE track_state (
                path TEXT PRIMARY KEY,
                position_ms INTEGER NOT NULL DEFAULT 0,
                is_listened INTEGER NOT NULL DEFAULT 0,
                title_override TEXT,
                artist_override TEXT,
                last_played_at INTEGER NOT NULL DEFAULT 0,
                published_at_sec INTEGER,
                published_year_only INTEGER NOT NULL DEFAULT 0,
                file_mtime_ms INTEGER NOT NULL DEFAULT 0
            )
            """.trimIndent()
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) {
            db.execSQL("ALTER TABLE track_state ADD COLUMN published_at_sec INTEGER")
            db.execSQL("ALTER TABLE track_state ADD COLUMN published_year_only INTEGER NOT NULL DEFAULT 0")
            db.execSQL("ALTER TABLE track_state ADD COLUMN file_mtime_ms INTEGER NOT NULL DEFAULT 0")
        }
    }

    private fun toContentValues(st: TrackState): ContentValues = ContentValues().apply {
        put("path", st.path)
        put("position_ms", st.positionMs.coerceAtLeast(0L))
        put("is_listened", if (st.isListened) 1 else 0)
        put("title_override", st.titleOverride)
        put("artist_override", st.artistOverride)
        put("last_played_at", st.lastPlayedAt)
        if (st.publishedAtSec != null) put("published_at_sec", st.publishedAtSec) else putNull("published_at_sec")
        put("published_year_only", if (st.publishedYearOnly) 1 else 0)
        put("file_mtime_ms", st.fileMtimeMs)
    }

    private val allColumns = arrayOf(
        "path",
        "position_ms",
        "is_listened",
        "title_override",
        "artist_override",
        "last_played_at",
        "published_at_sec",
        "published_year_only",
        "file_mtime_ms",
    )

    @Synchronized
    fun allStates(): Map<String, TrackState> {
        val out = HashMap<String, TrackState>()
        readableDatabase.query(
            "track_state",
            allColumns,
            null, null, null, null, null
        ).use { c ->
            while (c.moveToNext()) {
                val path = c.getString(0)
                out[path] = TrackState(
                    path = path,
                    positionMs = c.getLong(1),
                    isListened = c.getInt(2) != 0,
                    titleOverride = c.getString(3),
                    artistOverride = c.getString(4),
                    lastPlayedAt = c.getLong(5),
                    publishedAtSec = if (c.isNull(6)) null else c.getLong(6),
                    publishedYearOnly = c.getInt(7) != 0,
                    fileMtimeMs = c.getLong(8),
                )
            }
        }
        return out
    }

    @Synchronized
    fun getState(path: String): TrackState {
        readableDatabase.query(
            "track_state",
            allColumns,
            "path = ?",
            arrayOf(path),
            null, null, null,
        ).use { c ->
            if (c.moveToFirst()) {
                return TrackState(
                    path = c.getString(0),
                    positionMs = c.getLong(1),
                    isListened = c.getInt(2) != 0,
                    titleOverride = c.getString(3),
                    artistOverride = c.getString(4),
                    lastPlayedAt = c.getLong(5),
                    publishedAtSec = if (c.isNull(6)) null else c.getLong(6),
                    publishedYearOnly = c.getInt(7) != 0,
                    fileMtimeMs = c.getLong(8),
                )
            }
        }
        return TrackState(path = path)
    }

    @Synchronized
    fun savePosition(path: String, positionMs: Long, markListened: Boolean? = null) {
        val existing = getState(path)
        val updated = existing.copy(
            positionMs = positionMs.coerceAtLeast(0L),
            isListened = markListened ?: existing.isListened,
            lastPlayedAt = System.currentTimeMillis(),
        )
        writableDatabase.insertWithOnConflict("track_state", null, toContentValues(updated), SQLiteDatabase.CONFLICT_REPLACE)
        exportSnapshot()
    }

    @Synchronized
    fun setListened(path: String, listened: Boolean) {
        val existing = getState(path)
        val updated = existing.copy(
            positionMs = if (listened) 0L else existing.positionMs,
            isListened = listened,
        )
        writableDatabase.insertWithOnConflict("track_state", null, toContentValues(updated), SQLiteDatabase.CONFLICT_REPLACE)
        exportSnapshot()
    }

    @Synchronized
    fun setOverrides(path: String, title: String?, artist: String?) {
        val existing = getState(path)
        val updated = existing.copy(
            titleOverride = title?.trim()?.ifEmpty { null },
            artistOverride = artist?.trim()?.ifEmpty { null },
        )
        writableDatabase.insertWithOnConflict("track_state", null, toContentValues(updated), SQLiteDatabase.CONFLICT_REPLACE)
    }

    @Synchronized
    fun cachePublishedDate(path: String, mtimeMs: Long, parsed: ParsedDate?) {
        val existing = getState(path)
        val updated = existing.copy(
            publishedAtSec = parsed?.epochSec,
            publishedYearOnly = parsed?.yearOnly ?: false,
            fileMtimeMs = mtimeMs,
        )
        writableDatabase.insertWithOnConflict("track_state", null, toContentValues(updated), SQLiteDatabase.CONFLICT_REPLACE)
    }

    @Synchronized
    fun deleteState(path: String) {
        writableDatabase.delete("track_state", "path = ?", arrayOf(path))
        exportSnapshot()
    }

    @Synchronized
    fun exportSnapshot() {
        if (!Environment.isExternalStorageManager()) return
        try {
            val musicDir = File(Environment.getExternalStorageDirectory(), "Music")
            if (!musicDir.exists() && !musicDir.mkdirs()) return
            val root = JSONObject()
            for ((path, st) in allStates()) {
                if (!st.isListened && st.positionMs < 1000L) continue
                val entry = JSONObject().apply {
                    put("listened", st.isListened)
                    put("position_ms", st.positionMs)
                    put("last_played_at", st.lastPlayedAt)
                }
                root.put(path, entry)
            }
            val target = File(musicDir, ".kompakt-music-state.json")
            val tmp = File(musicDir, ".kompakt-music-state.json.tmp")
            tmp.writeText(root.toString(), Charsets.UTF_8)
            tmp.renameTo(target)
        } catch (_: Exception) {
        }
    }
}
