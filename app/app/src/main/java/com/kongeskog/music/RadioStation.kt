package com.kongeskog.music

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper

data class RadioStation(
    val id: String,
    val title: String,
    val place: String,
    val country: String,
    val streamUrl: String,
    val keptAtMillis: Long,
    val folder: String = "",
)

/** Kept radio stations, stored in the app's own database and playable offline. */
class RadioStore(context: Context) :
    SQLiteOpenHelper(context.applicationContext, "radio_stations.db", null, 1) {

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE radio_stations (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                place TEXT NOT NULL DEFAULT '',
                country TEXT NOT NULL DEFAULT '',
                stream_url TEXT NOT NULL,
                kept_at INTEGER NOT NULL DEFAULT 0,
                folder TEXT NOT NULL DEFAULT ''
            )
            """.trimIndent()
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    @Synchronized
    fun getAll(): List<RadioStation> {
        val out = ArrayList<RadioStation>()
        readableDatabase.query(
            "radio_stations",
            arrayOf("id", "title", "place", "country", "stream_url", "kept_at", "folder"),
            null, null, null, null, "kept_at DESC",
        ).use { c ->
            while (c.moveToNext()) {
                out += RadioStation(
                    id = c.getString(0),
                    title = c.getString(1),
                    place = c.getString(2),
                    country = c.getString(3),
                    streamUrl = c.getString(4),
                    keptAtMillis = c.getLong(5),
                    folder = c.getString(6),
                )
            }
        }
        return out
    }

    @Synchronized
    fun keep(station: RadioStation) {
        val values = ContentValues().apply {
            put("id", station.id)
            put("title", station.title)
            put("place", station.place)
            put("country", station.country)
            put("stream_url", station.streamUrl)
            put("kept_at", station.keptAtMillis)
            put("folder", station.folder)
        }
        writableDatabase.insertWithOnConflict("radio_stations", null, values, SQLiteDatabase.CONFLICT_REPLACE)
    }

    @Synchronized
    fun forget(id: String) {
        writableDatabase.delete("radio_stations", "id = ?", arrayOf(id))
    }

    @Synchronized
    fun forgetAll() {
        writableDatabase.delete("radio_stations", null, null)
    }
}
