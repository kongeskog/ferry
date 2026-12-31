package com.kongeskog.music

import android.content.ContentUris
import android.content.Context
import android.media.MediaScannerConnection
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale
import java.util.TimeZone

data class Track(
    val id: Long,
    val title: String,
    val artist: String,
    val album: String,
    val durationMs: Long,
    val path: String,
    val dateAddedSec: Long,
    val folder: String,
    val isPodcast: Boolean,
    val isAudiobook: Boolean = false,
    val publishedAtSec: Long? = null,
    val publishedYearOnly: Boolean = false,
    val positionMs: Long = 0L,
    val isListened: Boolean = false,
    val streamUrl: String? = null,
    val isRadio: Boolean = false,
) {
    val isMusic: Boolean
        get() = !isPodcast && !isAudiobook

    /** Only podcasts and audiobooks save/resume mid-track progress. */
    val supportsResume: Boolean
        get() = isPodcast || isAudiobook

    /** Podcast show/channel name, or album/folder fallback. */
    val showName: String
        get() = album.ifBlank { artist.takeUnless { it.equals("Unknown artist", ignoreCase = true) }.orEmpty() }
            .ifBlank { folder }

    /** Audiobook title: album tag, subfolder name (ignoring root "Audiobooks"), or track title. */
    val bookTitle: String
        get() = album.ifBlank {
            folder.takeUnless { it.equals("Audiobooks", ignoreCase = true) || it.equals("Storage", ignoreCase = true) }.orEmpty()
        }.ifBlank { title }

    /** Album name with folder fallback for music collections. */
    val albumOrFolder: String
        get() = album.ifBlank { folder }

    /** Concise secondary line: show name for podcasts, book/author for audiobooks, artist for music. */
    val displayArtist: String
        get() = if (artist.equals("Unknown artist", ignoreCase = true)) {
            Strings.get(R.string.unknown_artist, "Unknown artist")
        } else artist

    val subtitleLabel: String
        get() = when {
            isRadio -> Strings.get(R.string.radio_station, "Radio") + (if (displayArtist.isNotBlank()) " · $displayArtist" else "")
            isPodcast -> showName
            isAudiobook -> bookTitle.takeIf { it != title } ?: displayArtist
            else -> displayArtist
        }

    val inProgress: Boolean
        get() = supportsResume && !isListened && positionMs > 1000L

    val remainingMs: Long
        get() = if (inProgress) (durationMs - positionMs).coerceAtLeast(0L) else durationMs
}

data class BrowseGroup(
    val title: String,
    val subtitle: String,
    val tracks: List<Track>,
    val unlistenedCount: Int,
)

data class PlaylistModel(
    val name: String,
    val file: File,
    val trackPaths: List<String>,
)

enum class SortOrder(val label: Int) {
    NEWEST(R.string.sort_newest),
    RECENTLY_ADDED(R.string.sort_recently_added),
    UNLISTENED_FIRST(R.string.sort_unlistened_first),
    TITLE_ASC(R.string.sort_title_asc),
    TITLE_DESC(R.string.sort_title_desc),
    ARTIST_ASC(R.string.sort_artist_asc),
    DURATION_DESC(R.string.sort_duration_desc);

    companion object {
        fun fromName(name: String?): SortOrder =
            entries.firstOrNull { it.name == name } ?: RECENTLY_ADDED
    }
}

enum class CategoryFilter(val label: Int) {
    ALL(R.string.category_all),
    MUSIC(R.string.category_music),
    PODCASTS(R.string.category_podcasts),
    AUDIOBOOKS(R.string.category_audiobooks);

    companion object {
        fun fromName(name: String?): CategoryFilter =
            entries.firstOrNull { it.name == name } ?: ALL
    }
}

enum class StatusFilter(val label: Int) {
    ALL(R.string.status_all),
    UNLISTENED(R.string.status_unlistened),
    IN_PROGRESS(R.string.status_in_progress);

    companion object {
        fun fromName(name: String?): StatusFilter =
            entries.firstOrNull { it.name == name } ?: ALL
    }
}

enum class RepeatMode {
    OFF,
    ALL,
    ONE;

    fun next(): RepeatMode = when (this) {
        OFF -> ALL
        ALL -> ONE
        ONE -> OFF
    }
}

/**
 * Two-tier playback queue model:
 * - [userQueue] is the explicit queue, logically separate from the background context.
 *   The active track lives directly inside [userQueue] at [userQueueIndex], and completed
 *   queue items remain in place rather than being removed.
 * - [contextTracks] + [contextIndex] is the background list (Music, Playlist, Show…)
 *   whose [upcomingContext] hides tracks already in [userQueue] and resumes seamlessly
 *   once [userQueue] reaches its end.
 * - [originalContextTracks] snapshots the unshuffled context order while Shuffle is enabled
 *   so turning Shuffle off restores original order for remaining context tracks.
 */
data class PlaybackQueueState(
    val userQueue: List<Track> = emptyList(),
    val userQueueIndex: Int = -1,
    val contextName: String = "",
    val contextTracks: List<Track> = emptyList(),
    val contextIndex: Int = -1,
    val originalContextTracks: List<Track> = emptyList(),
    val history: List<Int> = emptyList(),
) {
    val currentTrack: Track?
        get() = userQueue.getOrNull(userQueueIndex)

    /** Indices into [contextTracks] strictly after [contextIndex] that are not already in [userQueue]. */
    internal val upcomingContextIndices: List<Int>
        get() {
            val start = (contextIndex + 1).coerceAtLeast(0)
            if (contextTracks.isEmpty() || start > contextTracks.lastIndex) return emptyList()
            val queuedPaths = userQueue.mapTo(HashSet()) { it.path }
            return (start..contextTracks.lastIndex).filter { contextTracks[it].path !in queuedPaths }
        }

    /** Upcoming tracks in the background context (deduplicated against [userQueue]). */
    val upcomingContext: List<Track>
        get() = upcomingContextIndices.map { contextTracks[it] }
}

object QueueLogic {
    private fun adjustIndexOnMove(idx: Int, from: Int, to: Int): Int = when {
        idx < 0 -> idx
        idx == from -> to
        from < idx && idx <= to -> idx - 1
        to <= idx && idx < from -> idx + 1
        else -> idx
    }

    fun startContext(
        current: PlaybackQueueState,
        contextName: String,
        tracks: List<Track>,
        startIndex: Int,
        shuffle: Boolean = false,
        shuffler: (List<Track>) -> List<Track> = { it.shuffled() },
    ): PlaybackQueueState {
        if (tracks.isEmpty()) return current
        val idx = startIndex.coerceIn(0, tracks.lastIndex)
        val tapped = tracks[idx]
        val pendingQueued = if (current.userQueueIndex in current.userQueue.indices) {
            current.userQueue.drop(current.userQueueIndex + 1).filterNot { it.path == tapped.path }
        } else {
            current.userQueue.filterNot { it.path == tapped.path }
        }
        val (ctxTracks, ctxIdx, origCtx) = if (shuffle && tracks.size > 1) {
            val others = tracks.filterIndexed { i, _ -> i != idx }
            Triple(listOf(tapped) + shuffler(others), 0, tracks)
        } else {
            Triple(tracks, idx, emptyList())
        }
        return PlaybackQueueState(
            userQueue = listOf(tapped) + pendingQueued,
            userQueueIndex = 0,
            contextName = contextName,
            contextTracks = ctxTracks,
            contextIndex = ctxIdx,
            originalContextTracks = origCtx,
            history = emptyList(),
        )
    }

    /** Insert immediately after the active track (starts playing immediately if idle). */
    fun playNext(current: PlaybackQueueState, track: Track): Pair<PlaybackQueueState, Boolean> {
        if (current.currentTrack == null) {
            val nextQueue = current.userQueue + track
            return current.copy(
                userQueue = nextQueue,
                userQueueIndex = nextQueue.lastIndex,
            ) to true
        }
        val insertAt = (current.userQueueIndex + 1).coerceIn(0, current.userQueue.size)
        val nextQueue = current.userQueue.toMutableList().apply { add(insertAt, track) }
        val nextHistory = current.history.map { if (it >= insertAt) it + 1 else it }
        return current.copy(
            userQueue = nextQueue,
            history = nextHistory,
        ) to false
    }

    /** Append to the end of the explicit queue (starts playing immediately if idle). */
    fun enqueue(current: PlaybackQueueState, track: Track): Pair<PlaybackQueueState, Boolean> {
        if (current.currentTrack == null) {
            val nextQueue = current.userQueue + track
            return current.copy(
                userQueue = nextQueue,
                userQueueIndex = nextQueue.lastIndex,
            ) to true
        }
        return current.copy(userQueue = current.userQueue + track) to false
    }

    /**
     * Toggle WYSIWYG shuffle in place:
     * - Turning ON shuffles upcoming items in both [userQueue] and [contextTracks] in place
     *   (keeping completed and active tracks untouched) and snapshots original context order.
     * - Turning OFF restores unplayed [contextTracks] to their original order.
     */
    fun setShuffle(
        current: PlaybackQueueState,
        enabled: Boolean,
        shuffler: (List<Track>) -> List<Track> = { it.shuffled() },
    ): PlaybackQueueState {
        if (enabled) {
            val (nextQueue, nextHistory) = if (
                current.userQueueIndex in current.userQueue.indices &&
                current.userQueueIndex + 1 < current.userQueue.lastIndex
            ) {
                val head = current.userQueue.subList(0, current.userQueueIndex + 1)
                val tail = shuffler(current.userQueue.subList(current.userQueueIndex + 1, current.userQueue.size))
                (head + tail) to current.history.filter { it <= current.userQueueIndex }
            } else {
                current.userQueue to current.history
            }
            val savedOriginal = current.originalContextTracks.ifEmpty { current.contextTracks }
            val nextContext = if (current.contextTracks.isNotEmpty()) {
                val splitAt = (current.contextIndex + 1).coerceIn(0, current.contextTracks.size)
                if (splitAt < current.contextTracks.lastIndex) {
                    current.contextTracks.subList(0, splitAt) +
                        shuffler(current.contextTracks.subList(splitAt, current.contextTracks.size))
                } else {
                    current.contextTracks
                }
            } else {
                current.contextTracks
            }
            return current.copy(
                userQueue = nextQueue,
                contextTracks = nextContext,
                originalContextTracks = savedOriginal,
                history = nextHistory,
            )
        }
        if (current.originalContextTracks.isEmpty()) return current
        val anchor = current.contextTracks.getOrNull(current.contextIndex)
        val restoredIdx = anchor?.let { a ->
            current.originalContextTracks.indexOfFirst { it.path == a.path }
        } ?: -1
        return current.copy(
            contextTracks = current.originalContextTracks,
            contextIndex = restoredIdx,
            originalContextTracks = emptyList(),
        )
    }

    /** Advance to the next track: userQueue first (keeping completed items), then deduplicated context. */
    fun advance(
        current: PlaybackQueueState,
        repeatMode: RepeatMode,
        shuffle: Boolean,
        fromCompletion: Boolean,
    ): PlaybackQueueState? {
        if (current.currentTrack == null) return null
        if (fromCompletion && repeatMode == RepeatMode.ONE) {
            return current
        }
        val nextHistory = (current.history + current.userQueueIndex).takeLast(50)

        // 1. Advance through userQueue first without removing completed items.
        if (current.userQueueIndex + 1 <= current.userQueue.lastIndex) {
            return current.copy(
                userQueueIndex = current.userQueueIndex + 1,
                history = nextHistory,
            )
        }

        // 2. Otherwise pull the next deduplicated track from the background context list into userQueue.
        val nextCtxIdx = current.upcomingContextIndices.firstOrNull()
        if (nextCtxIdx != null) {
            val nextTrack = current.contextTracks[nextCtxIdx]
            val nextQueue = current.userQueue + nextTrack
            return current.copy(
                userQueue = nextQueue,
                userQueueIndex = nextQueue.lastIndex,
                contextIndex = nextCtxIdx,
                history = nextHistory,
            )
        }

        // 3. End of both userQueue and context: wrap on Repeat ALL, else stop while keeping queue items.
        if (repeatMode == RepeatMode.ALL && current.userQueue.isNotEmpty()) {
            return current.copy(
                userQueueIndex = 0,
                history = nextHistory,
            )
        }
        return null
    }

    fun stepBack(current: PlaybackQueueState, repeatMode: RepeatMode): PlaybackQueueState? {
        if (current.userQueue.isEmpty()) return null
        val trimmedHistory = current.history.dropLastWhile {
            it !in current.userQueue.indices || it == current.userQueueIndex
        }
        if (trimmedHistory.isNotEmpty()) {
            return current.copy(
                userQueueIndex = trimmedHistory.last(),
                history = trimmedHistory.dropLast(1),
            )
        }
        if (current.userQueueIndex > 0) {
            return current.copy(userQueueIndex = current.userQueueIndex - 1)
        }
        if (current.contextTracks.isNotEmpty() && current.contextIndex > 0) {
            val prevCtxIdx = current.contextIndex - 1
            val prevTrack = current.contextTracks[prevCtxIdx]
            return current.copy(
                userQueue = listOf(prevTrack) + current.userQueue,
                userQueueIndex = 0,
                contextIndex = prevCtxIdx,
                history = current.history.map { it + 1 },
            )
        }
        val wrapIdx = if (repeatMode == RepeatMode.ALL) current.userQueue.lastIndex else 0
        return current.copy(userQueueIndex = wrapIdx)
    }

    /** Jump to any item in userQueue without removing earlier or skipped items. */
    fun jumpToUserQueue(current: PlaybackQueueState, queueIndex: Int): PlaybackQueueState? {
        if (queueIndex !in current.userQueue.indices) return null
        if (queueIndex == current.userQueueIndex) return current
        val nextHistory = if (current.userQueueIndex in current.userQueue.indices) {
            (current.history + current.userQueueIndex).takeLast(50)
        } else {
            current.history
        }
        return current.copy(
            userQueueIndex = queueIndex,
            history = nextHistory,
        )
    }

    /** Jump to an upcoming track from the deduplicated background context, adding it to userQueue as active. */
    fun jumpToUpcomingContext(current: PlaybackQueueState, upcomingOffset: Int): PlaybackQueueState? {
        val targetIdx = current.upcomingContextIndices.getOrNull(upcomingOffset) ?: return null
        val nextHistory = if (current.userQueueIndex in current.userQueue.indices) {
            (current.history + current.userQueueIndex).takeLast(50)
        } else {
            current.history
        }
        val targetTrack = current.contextTracks[targetIdx]
        val nextQueue = current.userQueue + targetTrack
        return current.copy(
            userQueue = nextQueue,
            userQueueIndex = nextQueue.lastIndex,
            contextIndex = targetIdx,
            history = nextHistory,
        )
    }

    fun moveUserQueueItem(current: PlaybackQueueState, from: Int, to: Int): PlaybackQueueState {
        if (from !in current.userQueue.indices || to !in current.userQueue.indices || from == to) return current
        val nextQueue = current.userQueue.toMutableList()
        val item = nextQueue.removeAt(from)
        nextQueue.add(to, item)
        return current.copy(
            userQueue = nextQueue,
            userQueueIndex = adjustIndexOnMove(current.userQueueIndex, from, to),
            history = current.history.map { adjustIndexOnMove(it, from, to) },
        )
    }

    /** Remove an item from userQueue; returns updated state and whether the active item was removed. */
    fun removeUserQueueItem(
        current: PlaybackQueueState,
        index: Int,
        repeatMode: RepeatMode = RepeatMode.OFF,
    ): Pair<PlaybackQueueState, Boolean> {
        if (index !in current.userQueue.indices) return current to false
        val newQueue = current.userQueue.toMutableList().apply { removeAt(index) }
        val newHistory = current.history.mapNotNull { h ->
            when {
                h == index -> null
                h > index -> h - 1
                else -> h
            }
        }
        val removedCurrent = index == current.userQueueIndex
        if (!removedCurrent) {
            val newIdx = if (index < current.userQueueIndex) current.userQueueIndex - 1 else current.userQueueIndex
            return current.copy(
                userQueue = newQueue,
                userQueueIndex = newIdx,
                history = newHistory,
            ) to false
        }

        if (index < newQueue.size) {
            return current.copy(
                userQueue = newQueue,
                userQueueIndex = index,
                history = newHistory,
            ) to true
        }

        val startCtx = (current.contextIndex + 1).coerceAtLeast(0)
        val remainingPaths = newQueue.mapTo(HashSet()) { it.path }
        val nextCtxIdx = if (current.contextTracks.isNotEmpty() && startCtx <= current.contextTracks.lastIndex) {
            (startCtx..current.contextTracks.lastIndex).firstOrNull {
                current.contextTracks[it].path !in remainingPaths
            }
        } else {
            null
        }
        if (nextCtxIdx != null) {
            val withNext = newQueue + current.contextTracks[nextCtxIdx]
            return current.copy(
                userQueue = withNext,
                userQueueIndex = withNext.lastIndex,
                contextIndex = nextCtxIdx,
                history = newHistory,
            ) to true
        }

        if (newQueue.isNotEmpty()) {
            val nextIdx = if (repeatMode == RepeatMode.ALL) 0 else newQueue.lastIndex
            return current.copy(
                userQueue = newQueue,
                userQueueIndex = nextIdx,
                history = newHistory,
            ) to true
        }

        return current.copy(
            userQueue = emptyList(),
            userQueueIndex = -1,
            history = emptyList(),
        ) to true
    }

    /** Remove all occurrences of [path] from userQueue, contextTracks, and originalContextTracks. */
    fun removeByPath(
        current: PlaybackQueueState,
        path: String,
        repeatMode: RepeatMode = RepeatMode.OFF,
    ): Pair<PlaybackQueueState, Boolean> {
        val newContext = current.contextTracks.filterNot { it.path == path }
        val removedUpToCtx = current.contextTracks
            .take((current.contextIndex + 1).coerceAtLeast(0))
            .count { it.path == path }
        val newCtxIdx = (current.contextIndex - removedUpToCtx).coerceIn(-1, newContext.lastIndex)
        var state = current.copy(
            contextTracks = newContext,
            contextIndex = newCtxIdx,
            originalContextTracks = current.originalContextTracks.filterNot { it.path == path },
        )
        for (i in state.userQueue.indices.reversed()) {
            if (i != state.userQueueIndex && state.userQueue[i].path == path) {
                state = removeUserQueueItem(state, i, repeatMode).first
            }
        }
        if (state.userQueueIndex in state.userQueue.indices && state.userQueue[state.userQueueIndex].path == path) {
            return removeUserQueueItem(state, state.userQueueIndex, repeatMode)
        }
        return state to false
    }

    fun clearUserQueue(current: PlaybackQueueState): PlaybackQueueState =
        current.copy(
            userQueue = emptyList(),
            userQueueIndex = -1,
            history = emptyList(),
        )
}

/** Pure helpers for filtering, sorting, metadata grouping, formatting, and `.m3u8` I/O. */
object LibraryLogic {
    /** Trim and collapse whitespace in a tag; MediaStore pads ID3 fields with spaces. */
    fun cleanTag(text: String?): String =
        text.orEmpty().trim().replace(Regex("\\s+"), " ")

    private fun tagKey(text: String): String = cleanTag(text).lowercase()

    fun filterTracks(
        tracks: List<Track>,
        category: CategoryFilter,
        status: StatusFilter,
    ): List<Track> = tracks.filter { track ->
        val catOk = when (category) {
            CategoryFilter.ALL -> true
            CategoryFilter.MUSIC -> track.isMusic
            CategoryFilter.PODCASTS -> track.isPodcast
            CategoryFilter.AUDIOBOOKS -> track.isAudiobook
        }
        val statusOk = when (status) {
            StatusFilter.ALL -> true
            StatusFilter.UNLISTENED -> !track.isListened
            StatusFilter.IN_PROGRESS -> track.inProgress
        }
        catOk && statusOk
    }

    fun sortTracks(tracks: List<Track>, sort: SortOrder): List<Track> = when (sort) {
        SortOrder.NEWEST -> tracks.sortedWith(
            compareByDescending<Track> { it.publishedAtSec ?: it.dateAddedSec }
                .thenByDescending { it.dateAddedSec }
                .thenBy { it.title.lowercase() }
        )
        SortOrder.RECENTLY_ADDED -> tracks.sortedWith(
            compareByDescending<Track> { it.dateAddedSec }.thenBy { it.title.lowercase() }
        )
        SortOrder.UNLISTENED_FIRST -> tracks.sortedWith(
            compareBy<Track> { it.isListened }
                .thenByDescending { it.publishedAtSec ?: it.dateAddedSec }
                .thenBy { it.title.lowercase() }
        )
        SortOrder.TITLE_ASC -> tracks.sortedBy { it.title.lowercase() }
        SortOrder.TITLE_DESC -> tracks.sortedByDescending { it.title.lowercase() }
        SortOrder.ARTIST_ASC -> tracks.sortedWith(
            compareBy<Track> { it.artist.lowercase() }.thenBy { it.title.lowercase() }
        )
        SortOrder.DURATION_DESC -> tracks.sortedWith(
            compareByDescending<Track> { it.durationMs }.thenBy { it.title.lowercase() }
        )
    }

    fun searchTracks(tracks: List<Track>, query: String): List<Track> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return tracks
        return tracks.filter { t ->
            t.title.lowercase().contains(q) ||
                t.artist.lowercase().contains(q) ||
                t.album.lowercase().contains(q) ||
                t.folder.lowercase().contains(q)
        }
    }

    fun groupByShows(tracks: List<Track>): List<BrowseGroup> =
        tracks.filter { it.isPodcast }
            .groupBy { it.showName }
            .entries
            .map { (show, list) ->
                val ordered = sortTracks(list, SortOrder.NEWEST)
                val unlistened = ordered.count { !it.isListened }
                val sub = if (unlistened > 0) {
                    Strings.get(R.string.show_subtitle_new, "$unlistened new · ${ordered.size}", unlistened, ordered.size)
                } else "${ordered.size}"
                BrowseGroup(show, sub, ordered, unlistened)
            }
            .sortedWith(
                compareByDescending<BrowseGroup> {
                    it.tracks.maxOfOrNull { t -> t.publishedAtSec ?: t.dateAddedSec } ?: 0L
                }.thenBy { it.title.lowercase() }
            )

    /** Natural alphanumeric compare so "Chapter 2" sorts before "Chapter 10". */
    fun naturalCompare(a: String, b: String): Int {
        var i = 0
        var j = 0
        while (i < a.length && j < b.length) {
            val ca = a[i]
            val cb = b[j]
            if (ca.isDigit() && cb.isDigit()) {
                var na = 0L
                while (i < a.length && a[i].isDigit()) {
                    na = na * 10L + (a[i] - '0')
                    i++
                }
                var nb = 0L
                while (j < b.length && b[j].isDigit()) {
                    nb = nb * 10L + (b[j] - '0')
                    j++
                }
                if (na != nb) return na.compareTo(nb)
            } else {
                val la = ca.lowercaseChar()
                val lb = cb.lowercaseChar()
                if (la != lb) return la.compareTo(lb)
                i++
                j++
            }
        }
        return a.length.compareTo(b.length)
    }

    fun groupByBooks(tracks: List<Track>): List<BrowseGroup> =
        tracks.filter { it.isAudiobook }
            .groupBy { it.bookTitle }
            .entries
            .map { (book, list) ->
                val ordered = list.sortedWith { x, y -> naturalCompare(x.title, y.title) }
                val unlistened = ordered.count { !it.isListened }
                val authors = ordered.map { it.artist }.filter { !it.equals("Unknown artist", ignoreCase = true) }.distinct()
                val author = authors.singleOrNull()
                val countPart = if (ordered.size == 1) {
                    formatDuration(ordered[0].durationMs)
                } else if (unlistened in 1 until ordered.size) {
                    Strings.get(R.string.book_subtitle_left, "$unlistened left · ${ordered.size}", unlistened, ordered.size)
                } else {
                    Strings.get(R.string.book_subtitle_parts, "${ordered.size} parts", ordered.size)
                }
                val sub = if (author != null) "$author · $countPart" else countPart
                BrowseGroup(book, sub, ordered, unlistened)
            }
            .sortedWith(compareByDescending<BrowseGroup> { it.tracks.maxOfOrNull { t -> t.dateAddedSec } ?: 0L }.thenBy { it.title.lowercase() })

    fun groupByArtists(tracks: List<Track>): List<BrowseGroup> =
        tracks.filter { it.isMusic }
            .groupBy { tagKey(it.artist) }
            .entries
            .map { (_, list) ->
                val artist = cleanTag(list.first().artist).ifBlank { "Unknown artist" }
                val ordered = sortTracks(list, SortOrder.TITLE_ASC)
                BrowseGroup(artist, "${ordered.size}", ordered, ordered.count { !it.isListened })
            }
            .sortedBy { it.title.lowercase() }

    fun groupByAlbums(tracks: List<Track>): List<BrowseGroup> =
        tracks.filter { it.isMusic }
            .groupBy { tagKey(it.albumOrFolder) }
            .entries
            .map { (_, list) ->
                val album = cleanTag(list.first().albumOrFolder)
                val ordered = sortTracks(list, SortOrder.RECENTLY_ADDED)
                val artists = ordered.map { cleanTag(it.artist) }.filter { it.isNotBlank() }.distinct()
                val by = if (artists.size == 1) artists.first() else Strings.get(R.string.various, "Various")
                BrowseGroup(album, "$by · ${ordered.size}", ordered, ordered.count { !it.isListened })
            }
            .sortedBy { it.title.lowercase() }

    fun parseM3u8(content: String, baseDir: File? = null): List<String> {
        val cleaned = content.removePrefix("\uFEFF")
        val result = ArrayList<String>()
        for (raw in cleaned.lineSequence()) {
            val line = raw.trim()
            if (line.isEmpty() || line.startsWith("#")) continue
            val resolved = if (line.startsWith("/") || baseDir == null) {
                line
            } else {
                File(baseDir, line).canonicalPath
            }
            if (resolved !in result) {
                result.add(resolved)
            }
        }
        return result
    }

    fun renderM3u8(tracks: List<Track>): String = buildString {
        append("#EXTM3U\n")
        val seen = HashSet<String>()
        for (t in tracks) {
            if (t.path.isBlank() || !seen.add(t.path)) continue
            val secs = (t.durationMs / 1000L).coerceAtLeast(0L)
            val label = if (t.artist.isBlank() || t.artist.equals("Unknown artist", ignoreCase = true)) {
                t.title
            } else {
                "${t.artist} - ${t.title}"
            }.replace('\n', ' ').replace('\r', ' ')
            append("#EXTINF:$secs,$label\n")
            append(t.path).append('\n')
        }
    }

    fun sanitizePlaylistName(name: String): String {
        val cleaned = name.trim()
            .replace(Regex("[<>:\"/\\\\|?*]"), "-")
            .replace(Regex("\\s+"), " ")
            .trim('.', ' ')
            .take(80)
        return cleaned.ifEmpty { "Playlist" }
    }

    fun formatDuration(ms: Long): String {
        val totalSecs = (ms / 1000L).coerceAtLeast(0L)
        val hours = totalSecs / 3600
        val mins = (totalSecs % 3600) / 60
        val secs = totalSecs % 60
        return if (hours > 0) {
            String.format("%d:%02d:%02d", hours, mins, secs)
        } else {
            String.format("%d:%02d", mins, secs)
        }
    }

    /** Human-readable remaining time for podcasts and audiobooks (e.g. "10 min 18 sec left"). */
    fun formatTimeLeft(remainingMs: Long): String {
        val totalSecs = (remainingMs / 1000L).coerceAtLeast(0L)
        val hours = totalSecs / 3600L
        val mins = (totalSecs % 3600L) / 60L
        val secs = totalSecs % 60L
        return when {
            hours > 0L -> if (mins > 0L) {
                Strings.get(R.string.time_left_hr_min, "$hours hr $mins min left", hours, mins)
            } else Strings.get(R.string.time_left_hr, "$hours hr left", hours)
            mins > 0L -> if (secs > 0L) {
                Strings.get(R.string.time_left_min_sec, "$mins min $secs sec left", mins, secs)
            } else Strings.get(R.string.time_left_min, "$mins min left", mins)
            else -> Strings.get(R.string.time_left_sec, "$secs sec left", secs)
        }
    }

    /** Concise spoken-word duration for unstarted podcasts and audiobooks (e.g. "45 min", "1 hr 12 min"). */
    fun formatLengthWords(durationMs: Long): String {
        val totalSecs = (durationMs / 1000L).coerceAtLeast(0L)
        val hours = totalSecs / 3600L
        val mins = (totalSecs % 3600L) / 60L
        val secs = totalSecs % 60L
        return when {
            hours > 0L -> if (mins > 0L) {
                Strings.get(R.string.length_hr_min, "$hours hr $mins min", hours, mins)
            } else Strings.get(R.string.length_hr, "$hours hr", hours)
            mins > 0L -> Strings.get(R.string.length_min, "$mins min", mins)
            else -> Strings.get(R.string.length_sec, "$secs sec", secs)
        }
    }

    /** Formats a UTC publication/upload date ("Nov 28" for current year, "Nov 28, 2025" otherwise, or "2021" if year-only). */
    fun formatUploadDate(
        epochSec: Long,
        yearOnly: Boolean = false,
        nowMs: Long = System.currentTimeMillis(),
    ): String {
        val utc = TimeZone.getTimeZone("UTC")
        val date = Date(epochSec * 1000L)
        val cal = Calendar.getInstance(utc).apply { time = date }
        val nowCal = Calendar.getInstance(utc).apply { timeInMillis = nowMs }
        val pattern = when {
            yearOnly -> "yyyy"
            cal.get(Calendar.YEAR) == nowCal.get(Calendar.YEAR) ->
                Strings.get(R.string.date_format_current_year, "MMM d")
            else -> Strings.get(R.string.date_format_full, "MMM d, yyyy")
        }
        val locale = if (Strings.ready) Locale.getDefault() else Locale.US
        return SimpleDateFormat(pattern, locale).apply { timeZone = utc }.format(date)
    }
}

class MediaLibrary(
    private val context: Context,
    private val stateStore: TrackStateStore,
) {
    fun loadTracks(): List<Track> {
        val states = stateStore.allStates()
        val ferryMeta = AudioDateParser.loadFerryMetadata(
            File(Environment.getExternalStorageDirectory(), "Music/.ferry-metadata.json")
        )
        val tracks = ArrayList<Track>()
        val projection = arrayOf(
            MediaStore.Audio.Media._ID,
            MediaStore.Audio.Media.TITLE,
            MediaStore.Audio.Media.ARTIST,
            MediaStore.Audio.Media.ALBUM,
            MediaStore.Audio.Media.DURATION,
            MediaStore.Audio.Media.DATA,
            MediaStore.Audio.Media.DATE_ADDED,
            MediaStore.Audio.Media.IS_PODCAST,
            MediaStore.Audio.Media.IS_AUDIOBOOK,
        )
        val selection =
            "(${MediaStore.Audio.Media.IS_MUSIC} != 0 OR " +
                "${MediaStore.Audio.Media.IS_PODCAST} != 0 OR " +
                "${MediaStore.Audio.Media.IS_AUDIOBOOK} != 0)"

        context.contentResolver.query(
            MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
            projection,
            selection,
            null,
            "${MediaStore.Audio.Media.DATE_ADDED} DESC"
        )?.use { cursor ->
            val idIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media._ID)
            val titleIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.TITLE)
            val artistIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.ARTIST)
            val albumIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.ALBUM)
            val durIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.DURATION)
            val dataIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.DATA)
            val dateIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.DATE_ADDED)
            val podIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.IS_PODCAST)
            val bookIdx = cursor.getColumnIndexOrThrow(MediaStore.Audio.Media.IS_AUDIOBOOK)

            while (cursor.moveToNext()) {
                val path = cursor.getString(dataIdx) ?: continue
                val file = File(path)
                if (path.isBlank() || !file.exists()) continue
                val state = states[path]
                val rawTitle = state?.titleOverride?.trim()?.takeIf { it.isNotBlank() }
                    ?: LibraryLogic.cleanTag(cursor.getString(titleIdx)).takeIf { it.isNotBlank() }
                    ?: file.nameWithoutExtension
                val rawArtist = state?.artistOverride?.trim()?.takeIf { it.isNotBlank() }
                    ?: LibraryLogic.cleanTag(cursor.getString(artistIdx))
                        .takeIf { it.isNotBlank() && it != "<unknown>" }
                    ?: "Unknown artist"
                val album = LibraryLogic.cleanTag(cursor.getString(albumIdx))
                    .takeIf { it != "<unknown>" }.orEmpty()
                val duration = cursor.getLong(durIdx).coerceAtLeast(0L)
                val dateAdded = cursor.getLong(dateIdx)
                val isAudiobook = cursor.getInt(bookIdx) != 0 ||
                    path.contains("/Audiobooks/", ignoreCase = true) ||
                    path.endsWith(".m4b", ignoreCase = true)
                val isPodcast = !isAudiobook && (
                    cursor.getInt(podIdx) != 0 ||
                        path.contains("/Podcasts/", ignoreCase = true)
                    )
                val folder = file.parentFile?.name ?: "Storage"

                // Resolve true upload/release date (embedded tag -> Ferry metadata -> filename YYYY-MM-DD prefix).
                // Never fall back to dateAdded (download time).
                val mtime = file.lastModified()
                val embedded = if (state != null && state.fileMtimeMs == mtime && mtime > 0L) {
                    state.publishedAtSec?.let { ParsedDate(it, state.publishedYearOnly) }
                } else {
                    val parsed = AudioDateParser.parseFile(file)
                    stateStore.cachePublishedDate(path, mtime, parsed)
                    parsed
                }
                val ferrySec = ferryMeta[path]
                val resolved = when {
                    embedded != null && !embedded.yearOnly -> embedded
                    ferrySec != null -> ParsedDate(ferrySec, yearOnly = false)
                    embedded != null -> embedded
                    else -> AudioDateParser.parseFilenameDate(file)
                }
                val publishedAtSec = resolved?.epochSec
                val publishedYearOnly = resolved?.yearOnly ?: false

                tracks.add(
                    Track(
                        id = cursor.getLong(idIdx),
                        title = rawTitle,
                        artist = rawArtist,
                        album = album,
                        durationMs = duration,
                        path = path,
                        dateAddedSec = dateAdded,
                        folder = folder,
                        isPodcast = isPodcast,
                        isAudiobook = isAudiobook,
                        publishedAtSec = publishedAtSec,
                        publishedYearOnly = publishedYearOnly,
                        positionMs = if (isPodcast || isAudiobook) state?.positionMs ?: 0L else 0L,
                        isListened = if (isPodcast || isAudiobook) state?.isListened ?: false else false,
                    )
                )
            }
        }
        return tracks
    }

    fun deleteTrack(track: Track, playlistStore: PlaylistStore): Boolean {
        val file = File(track.path)
        val deletedFile = !file.exists() || file.delete()
        val uri = ContentUris.withAppendedId(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, track.id)
        try {
            context.contentResolver.delete(uri, null, null)
        } catch (_: Exception) {
        }
        if (deletedFile) {
            MediaScannerConnection.scanFile(context, arrayOf(track.path), null, null)
            stateStore.deleteState(track.path)
            playlistStore.removePathFromAllPlaylists(track.path)
        }
        return deletedFile
    }
}

class PlaylistStore {
    val playlistsDir: File
        get() = File(Environment.getExternalStorageDirectory(), "Music/Playlists")

    fun canWrite(): Boolean = Environment.isExternalStorageManager()

    fun loadPlaylists(): List<PlaylistModel> {
        val dir = playlistsDir
        if (!dir.isDirectory) return emptyList()
        val files = dir.listFiles { f ->
            f.isFile && (f.name.endsWith(".m3u8", ignoreCase = true) ||
                f.name.endsWith(".m3u", ignoreCase = true))
        } ?: return emptyList()

        return files.sortedBy { it.nameWithoutExtension.lowercase() }.map { file ->
            val paths = try {
                LibraryLogic.parseM3u8(file.readText(Charsets.UTF_8), dir)
            } catch (_: Exception) {
                emptyList()
            }
            PlaylistModel(
                name = file.nameWithoutExtension,
                file = file,
                trackPaths = paths,
            )
        }
    }

    fun createPlaylist(name: String, tracks: List<Track> = emptyList()): PlaylistModel? {
        val safe = LibraryLogic.sanitizePlaylistName(name)
        val dir = playlistsDir
        if (!dir.exists() && !dir.mkdirs()) return null
        val file = File(dir, "$safe.m3u8")
        return try {
            val content = if (tracks.isEmpty()) "#EXTM3U\n" else LibraryLogic.renderM3u8(tracks)
            file.writeText(content, Charsets.UTF_8)
            PlaylistModel(safe, file, tracks.map { it.path }.distinct())
        } catch (_: Exception) {
            null
        }
    }

    fun renamePlaylist(playlist: PlaylistModel, newName: String): String? {
        val safe = LibraryLogic.sanitizePlaylistName(newName)
        val target = File(playlistsDir, "$safe.m3u8")
        if (target.exists() && target != playlist.file) return null
        return try {
            if (playlist.file.renameTo(target)) safe else null
        } catch (_: Exception) {
            null
        }
    }

    fun deletePlaylist(playlist: PlaylistModel): Boolean = try {
        playlist.file.delete()
    } catch (_: Exception) {
        false
    }

    fun savePlaylist(playlist: PlaylistModel, tracks: List<Track>): Boolean = try {
        playlistsDir.mkdirs()
        playlist.file.writeText(LibraryLogic.renderM3u8(tracks), Charsets.UTF_8)
        true
    } catch (_: Exception) {
        false
    }

    fun addTracks(playlist: PlaylistModel, toAdd: List<Track>, allTracksByPath: Map<String, Track>): Boolean {
        val existing = playlist.trackPaths.mapNotNull { allTracksByPath[it] }
        val existingPaths = existing.map { it.path }.toHashSet()
        val combined = existing + toAdd.filter { it.path !in existingPaths }
        return savePlaylist(playlist, combined)
    }

    fun removePathFromAllPlaylists(path: String) {
        if (!canWrite()) return
        for (pl in loadPlaylists()) {
            if (path in pl.trackPaths) {
                val kept = pl.trackPaths.filter { it != path }
                val content = buildString {
                    append("#EXTM3U\n")
                    kept.forEach { append(it).append('\n') }
                }
                try {
                    pl.file.writeText(content, Charsets.UTF_8)
                } catch (_: Exception) {
                }
            }
        }
    }
}
