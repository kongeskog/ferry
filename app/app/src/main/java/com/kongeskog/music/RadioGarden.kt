package com.kongeskog.music

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.util.concurrent.TimeUnit

data class RadioPlace(
    val id: String,
    val title: String,
    val country: String,
    val stationCount: Int,
    val latitude: Double = 0.0,
    val longitude: Double = 0.0,
)

data class RadioSearchResults(
    val places: List<RadioPlace>,
    val channels: List<RadioChannel>,
)

data class RadioChannel(
    val id: String,
    val title: String,
    val place: String,
    val country: String,
    val streamUrl: String? = null,
)

/**
 * The station list behind radio.garden. A kept station stores its resolved stream
 * address, so it keeps playing even if the directory changes or goes away.
 * Ported from jimeikin.
 */
object RadioGarden {
    private const val BASE = "https://radio.garden/api/ara/content"
    private const val UA = "Mozilla/5.0 (Linux; Android 13) Ferry"

    private val http = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .followRedirects(false)
        .build()

    @Volatile
    private var places: List<RadioPlace>? = null

    private fun get(url: String): String? = try {
        val request = Request.Builder().url(url).header("User-Agent", UA).build()
        http.newBuilder().followRedirects(true).build().newCall(request).execute().use { response ->
            if (response.isSuccessful) response.body?.string() else null
        }
    } catch (e: Exception) {
        android.util.Log.w("RadioGarden", "fetch failed: ${url.toHttpUrlOrNull()?.host ?: "an address"}: ${e.javaClass.simpleName}")
        null
    }

    suspend fun places(): List<RadioPlace> = withContext(Dispatchers.IO) {
        places?.let { return@withContext it }
        val body = get("$BASE/places") ?: return@withContext emptyList()
        val parsed = try {
            val list = JSONObject(body).getJSONObject("data").getJSONArray("list")
            (0 until list.length()).mapNotNull { i ->
                val item = list.optJSONObject(i) ?: return@mapNotNull null
                val url = item.optString("url")
                val id = url.substringAfterLast('/').takeIf { it.isNotBlank() } ?: return@mapNotNull null
                RadioPlace(
                    id = id,
                    title = item.optString("title").ifBlank { return@mapNotNull null },
                    country = item.optString("country").ifBlank { "Elsewhere" },
                    stationCount = item.optInt("size", 0),
                    longitude = item.optJSONArray("geo")?.optDouble(0, 0.0) ?: 0.0,
                    latitude = item.optJSONArray("geo")?.optDouble(1, 0.0) ?: 0.0,
                )
            }
        } catch (e: Exception) {
            android.util.Log.w("RadioGarden", "could not read the place list", e)
            emptyList()
        }
        places = parsed
        parsed
    }

    suspend fun countries(): List<Pair<String, Int>> = withContext(Dispatchers.IO) {
        places()
            .groupBy { it.country }
            .map { (country, towns) -> country to towns.sumOf { it.stationCount } }
            .sortedBy { it.first.lowercase() }
    }

    suspend fun placesIn(country: String): List<RadioPlace> = withContext(Dispatchers.IO) {
        places()
            .filter { it.country == country && it.stationCount > 0 }
            .sortedBy { it.title.lowercase() }
    }

    suspend fun channelsIn(place: RadioPlace): List<RadioChannel> = withContext(Dispatchers.IO) {
        val body = get("$BASE/page/${place.id}/channels") ?: return@withContext emptyList()
        try {
            val items = JSONObject(body)
                .getJSONObject("data")
                .getJSONArray("content")
                .getJSONObject(0)
                .getJSONArray("items")
            (0 until items.length()).mapNotNull { i ->
                val page = items.optJSONObject(i)?.optJSONObject("page") ?: return@mapNotNull null
                val id = page.optString("url").substringAfterLast('/').takeIf { it.isNotBlank() } ?: return@mapNotNull null
                RadioChannel(
                    id = id,
                    title = page.optString("title").ifBlank { return@mapNotNull null },
                    place = page.optJSONObject("place")?.optString("title") ?: place.title,
                    country = page.optJSONObject("country")?.optString("title") ?: place.country,
                )
            }.sortedBy { it.title.lowercase() }
        } catch (e: Exception) {
            android.util.Log.w("RadioGarden", "could not read ${place.title}'s stations", e)
            emptyList()
        }
    }

    suspend fun search(query: String): RadioSearchResults = withContext(Dispatchers.IO) {
        val trimmed = query.trim()
        if (trimmed.length < 2) return@withContext RadioSearchResults(emptyList(), emptyList())
        val encoded = java.net.URLEncoder.encode(trimmed, "UTF-8")
        val body = get("https://radio.garden/api/search?q=$encoded")
            ?: return@withContext RadioSearchResults(emptyList(), emptyList())
        val places = mutableListOf<RadioPlace>()
        val channels = mutableListOf<RadioChannel>()
        try {
            val hits = JSONObject(body).getJSONObject("hits").getJSONArray("hits")
            for (i in 0 until hits.length()) {
                val source = hits.optJSONObject(i)?.optJSONObject("_source") ?: continue
                val page = source.optJSONObject("page") ?: continue
                val id = page.optString("url").substringAfterLast('/').takeIf { it.isNotBlank() } ?: continue
                when (source.optString("type")) {
                    "place" -> places += RadioPlace(
                        id = id,
                        title = page.optString("title"),
                        country = page.optString("subtitle").ifBlank { "Elsewhere" },
                        stationCount = page.optInt("count", 0),
                    )
                    "channel" -> channels += RadioChannel(
                        id = id,
                        title = page.optString("title"),
                        place = page.optJSONObject("place")?.optString("title").orEmpty(),
                        country = page.optJSONObject("country")?.optString("title").orEmpty(),
                    )
                }
            }
        } catch (e: Exception) {
            android.util.Log.w("RadioGarden", "search failed", e)
        }
        RadioSearchResults(places, channels)
    }

    /** The actual stream behind a radio.garden channel (their .mp3 URL redirects). */
    suspend fun resolveStream(channelId: String): String? = withContext(Dispatchers.IO) {
        try {
            val request = Request.Builder()
                .url("$BASE/listen/$channelId/channel.mp3")
                .header("User-Agent", UA)
                .build()
            http.newCall(request).execute().use { response ->
                response.header("Location")?.takeIf { it.isNotBlank() }
                    ?: if (response.isSuccessful) response.request.url.toString() else null
            }
        } catch (e: Exception) {
            android.util.Log.w("RadioGarden", "could not resolve $channelId", e)
            null
        }
    }
}
