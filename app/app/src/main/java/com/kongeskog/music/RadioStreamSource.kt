package com.kongeskog.music

import android.media.MediaDataSource
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.Closeable
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Feeds a live radio stream to MediaPlayer as bytes arrive. MediaPlayer's own
 * HTTP source waits for a large buffer before it prepares, which delayed the
 * start of a 128 kbit/s station by several seconds; reading through OkHttp
 * here hands over the first frames and lets playback begin at once.
 */
class RadioStreamSource(private val url: String) : MediaDataSource(), Closeable {
    private val lock = Object()
    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .followRedirects(true)
        .followSslRedirects(true)
        .build()

    private val chunks = ArrayList<Pair<Long, ByteArray>>()
    private var total = 0L
    private var ended = false
    private var failure: String? = null
    private var call: Call? = null
    private var closed = false
    private var generation = 0

    init {
        open()
    }

    private fun open() {
        val gen = ++generation
        ended = false
        failure = null
        total = 0L
        chunks.clear()
        val request = Request.Builder()
            .url(url)
            .header("User-Agent", "Mozilla/5.0 (Linux; Android 13) Ferry")
            .build()
        val newCall = client.newCall(request)
        call = newCall
        Thread {
            var response: okhttp3.Response? = null
            try {
                response = newCall.execute()
                if (!response.isSuccessful) {
                    throw IOException("HTTP ${response.code}")
                }
                val source = response.body?.source() ?: throw IOException("empty stream")
                val scratch = ByteArray(8 * 1024)
                while (true) {
                    // A plain read hands over whatever has arrived; readByteArray
                    // would wait for the whole block and delay the first frames.
                    val count = source.read(scratch, 0, scratch.size)
                    if (count < 0) break
                    if (count == 0) continue
                    val data = scratch.copyOf(count)
                    var stillOpen = false
                    synchronized(lock) {
                        if (gen == generation && !closed) {
                            chunks.add(total to data)
                            total += data.size
                            lock.notifyAll()
                            stillOpen = true
                        }
                    }
                    if (!stillOpen) break
                }
            } catch (e: Exception) {
                synchronized(lock) {
                    if (gen == generation && !closed) {
                        failure = e.message ?: e.javaClass.simpleName
                    }
                }
            } finally {
                try {
                    response?.close()
                } catch (_: Exception) {
                }
                synchronized(lock) {
                    if (gen == generation) {
                        ended = true
                        lock.notifyAll()
                    }
                }
            }
        }.apply {
            name = "FerryRadioStream"
            isDaemon = true
            start()
        }
    }

    override fun getSize(): Long = -1L

    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (size == 0) return 0
        if (position < 0) throw IOException("negative position")
        synchronized(lock) {
            if (closed) return -1
            while (true) {
                while (total <= position && !closed && !ended && failure == null) {
                    lock.wait(500)
                }
                if (closed) return -1
                if (failure != null) throw IOException(failure)
                if (total <= position) return -1
                val first = chunks.firstOrNull()
                if (first == null || position < first.first) {
                    // A seek before the oldest buffered byte: start a fresh connection.
                    call?.cancel()
                    open()
                    continue
                }
                val copy = copyFromChunks(position, buffer, offset, size)
                if (copy >= 0) {
                    prune(position)
                    return copy
                }
                // The requested offset fell into a hole left by pruning.
                call?.cancel()
                open()
            }
        }
    }

    /** Copies whatever is buffered at [position]; -1 if that offset was pruned. */
    private fun copyFromChunks(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        var copied = 0
        while (copied < size) {
            val target = position + copied
            val chunk = chunks.firstOrNull { target >= it.first && target < it.first + it.second.size }
            if (chunk == null) {
                if (target >= total) break
                return -1
            }
            val inChunk = (target - chunk.first).toInt()
            val take = minOf(size - copied, chunk.second.size - inChunk)
            System.arraycopy(chunk.second, inChunk, buffer, offset + copied, take)
            copied += take
        }
        return copied
    }

    /** Drops older chunks except the first, which MediaPlayer seeks back into while preparing. */
    private fun prune(position: Long) {
        while (chunks.size > 2) {
            val second = chunks[1]
            if (second.first + second.second.size + 256 * 1024 < position) {
                chunks.removeAt(1)
            } else {
                break
            }
        }
    }

    override fun close() {
        synchronized(lock) {
            closed = true
            call?.cancel()
            lock.notifyAll()
        }
    }
}
