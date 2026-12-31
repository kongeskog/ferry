package com.kongeskog.music

import android.content.Context

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.TimeUnit

/**
 * A station added by its stream address: the stream itself, a .m3u/.pls playlist that
 * names it, or an HLS .m3u8 playlist. Ported from jimeikin without the media3 player.
 */
object RadioAddress {
    sealed interface Outcome {
        data class Plays(val streamUrl: String) : Outcome
        data object NotAnAddress : Outcome
        data object Unreachable : Outcome
        data object EmptyPlaylist : Outcome
        data object DoesNotPlay : Outcome
    }

    private val http = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .followRedirects(true)
        .followSslRedirects(true)
        .build()

    private const val USER_AGENT = "Mozilla/5.0 (Linux; Android 13) Ferry"
    private const val PLAYLIST_BYTES = 64 * 1024L

    fun normalise(input: String): String? {
        val trimmed = input.trim()
        if (trimmed.isEmpty() || trimmed.any { it.isWhitespace() }) return null
        val withScheme = if ("://" in trimmed) trimmed else "https://$trimmed"
        val url = withScheme.toHttpUrlOrNull() ?: return null
        return url.toString()
    }

    suspend fun check(context: Context, input: String): Outcome {
        val address = normalise(input) ?: return Outcome.NotAnAddress
        return followPlaylists(address, depth = 0)
    }

    private suspend fun followPlaylists(address: String, depth: Int): Outcome = withContext(Dispatchers.IO) {
        try {
            val request = Request.Builder().url(address).header("User-Agent", USER_AGENT).build()
            http.newCall(request).execute().use { response ->
                if (!response.isSuccessful) return@withContext Outcome.Unreachable
                val finalUrl = response.request.url.toString()
                val type = response.header("Content-Type").orEmpty().lowercase()
                val path = response.request.url.encodedPath.lowercase()
                val isPls = "scpls" in type || path.endsWith(".pls")
                val isM3u = "mpegurl" in type || path.endsWith(".m3u") || path.endsWith(".m3u8")
                if (!isPls && !isM3u) {
                    if ("text/html" in type) return@withContext Outcome.DoesNotPlay
                    return@withContext Outcome.Plays(finalUrl)
                }
                val text = response.body?.source()?.let { source ->
                    source.request(PLAYLIST_BYTES)
                    source.buffer.clone().readUtf8()
                }.orEmpty()
                if (isM3u && "#EXT-X-" in text) return@withContext Outcome.Plays(finalUrl)
                val named = text.lineSequence()
                    .map { it.trim() }
                    .mapNotNull { line ->
                        if (isPls) Regex("^File\\d+=(.+)$", RegexOption.IGNORE_CASE).find(line)?.groupValues?.get(1)?.trim()
                        else line.takeIf { it.isNotEmpty() && !it.startsWith("#") }
                    }
                    .mapNotNull { response.request.url.resolve(it)?.toString() }
                    .firstOrNull { it.startsWith("http://") || it.startsWith("https://") }
                    ?: return@withContext Outcome.EmptyPlaylist
                if (depth < 1) followPlaylists(named, depth + 1) else Outcome.Plays(named)
            }
        } catch (e: Exception) {
            android.util.Log.w("RadioAddress", "could not open a station at ${address.toHttpUrlOrNull()?.host ?: "an address"}: ${e.javaClass.simpleName}")
            Outcome.Unreachable
        }
    }
}
