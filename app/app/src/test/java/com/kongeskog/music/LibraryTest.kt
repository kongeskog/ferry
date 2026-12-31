package com.kongeskog.music

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files

class LibraryTest {
    private fun track(
        id: Long,
        title: String,
        artist: String = "Artist",
        album: String = "",
        dateAdded: Long = 100L,
        durationMs: Long = 180_000L,
        isPodcast: Boolean = false,
        isAudiobook: Boolean = false,
        folder: String? = null,
        isListened: Boolean = false,
        positionMs: Long = 0L,
    ) = Track(
        id = id,
        title = title,
        artist = artist,
        album = album,
        durationMs = durationMs,
        path = "/storage/emulated/0/${if (isAudiobook) "Audiobooks" else if (isPodcast) "Podcasts" else "Music"}/$title.mp3",
        dateAddedSec = dateAdded,
        folder = folder ?: if (isAudiobook) "Audiobooks" else if (isPodcast) "Podcasts" else "Music",
        isPodcast = isPodcast,
        isAudiobook = isAudiobook,
        positionMs = positionMs,
        isListened = isListened,
    )

    @Test
    fun m3u8_round_trip_deduplicates_paths() {
        val t1 = track(1, "Alpha", "Artist A", durationMs = 215_000L)
        val t2 = track(2, "Beta", "Artist B", durationMs = 120_000L)
        val rendered = LibraryLogic.renderM3u8(listOf(t1, t1, t2))
        assertEquals(
            listOf(t1.path, t2.path),
            LibraryLogic.parseM3u8(rendered)
        )
    }

    @Test
    fun orthogonal_filters_sort_and_grouping_work() {
        val oldListened = track(1, "A Song", artist = "Band", album = "Debut", dateAdded = 10L, isListened = true)
        val newPod = track(2, "Ep 2", artist = "Host", album = "My Show", dateAdded = 50L, isPodcast = true, positionMs = 30_000L)
        val midSong = track(3, "M Song", artist = "Band", album = "Debut", dateAdded = 30L)
        val all = listOf(oldListened, newPod, midSong)

        assertEquals(
            listOf(newPod, midSong),
            LibraryLogic.filterTracks(all, CategoryFilter.ALL, StatusFilter.UNLISTENED)
        )
        assertEquals(
            listOf(newPod),
            LibraryLogic.filterTracks(all, CategoryFilter.PODCASTS, StatusFilter.UNLISTENED)
        )
        assertEquals(
            listOf(newPod),
            LibraryLogic.filterTracks(all, CategoryFilter.PODCASTS, StatusFilter.IN_PROGRESS)
        )
        assertEquals(
            listOf(newPod, midSong, oldListened),
            LibraryLogic.sortTracks(all, SortOrder.RECENTLY_ADDED)
        )
        val shows = LibraryLogic.groupByShows(all)
        assertEquals(1, shows.size)
        assertEquals("My Show", shows[0].title)
        assertEquals(1, shows[0].unlistenedCount)
        val albums = LibraryLogic.groupByAlbums(all)
        assertEquals("Debut", albums[0].title)
        assertEquals(2, albums[0].tracks.size)
    }

    @Test
    fun repeat_mode_cycles_all_three_states() {
        assertEquals(RepeatMode.ALL, RepeatMode.OFF.next())
        assertEquals(RepeatMode.ONE, RepeatMode.ALL.next())
        assertEquals(RepeatMode.OFF, RepeatMode.ONE.next())
    }

    @Test
    fun two_tier_queue_keeps_current_inline_preserves_completed_and_separates_context() {
        val lib = listOf(track(1, "One"), track(2, "Two"), track(3, "Three"))
        val q1 = track(10, "Queued First")
        val q2 = track(11, "Queued Second")

        // Starts playing Library at track 1 ("One") — current track is in userQueue, rest stays in upcomingContext.
        var st = QueueLogic.startContext(PlaybackQueueState(), "Library", lib, 0)
        assertEquals("One", st.currentTrack?.title)
        assertEquals(0, st.userQueueIndex)
        assertEquals(listOf("One"), st.userQueue.map { it.title })
        assertEquals(listOf("Two", "Three"), st.upcomingContext.map { it.title })

        // Enqueue two songs — they play immediately after "One" in FIFO order, separate from Library.
        val (s1, started1) = QueueLogic.enqueue(st, q1)
        assertEquals(false, started1)
        val (s2, started2) = QueueLogic.enqueue(s1, q2)
        assertEquals(false, started2)
        st = s2
        assertEquals(listOf("One", "Queued First", "Queued Second"), st.userQueue.map { it.title })
        assertEquals(listOf("Two", "Three"), st.upcomingContext.map { it.title })

        // Completing each queue item advances userQueueIndex without removing completed items.
        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!!
        assertEquals("Queued First", st.currentTrack?.title)
        assertEquals(1, st.userQueueIndex)
        assertEquals(listOf("One", "Queued First", "Queued Second"), st.userQueue.map { it.title })
        assertEquals(listOf("Two", "Three"), st.upcomingContext.map { it.title })

        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!!
        assertEquals("Queued Second", st.currentTrack?.title)
        assertEquals(2, st.userQueueIndex)
        assertEquals(listOf("One", "Queued First", "Queued Second"), st.userQueue.map { it.title })

        // Once userQueue finishes, resumes Library ("Two", then "Three") without deleting prior queue items.
        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!!
        assertEquals("Two", st.currentTrack?.title)
        assertEquals(listOf("One", "Queued First", "Queued Second", "Two"), st.userQueue.map { it.title })
        assertEquals(listOf("Three"), st.upcomingContext.map { it.title })

        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!!
        assertEquals("Three", st.currentTrack?.title)
        assertEquals(listOf("One", "Queued First", "Queued Second", "Two", "Three"), st.userQueue.map { it.title })
        assertEquals(emptyList<Track>(), st.upcomingContext)

        // End of queue with Repeat OFF stops advancing while keeping all items intact.
        assertEquals(null, QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true))
        assertEquals(5, st.userQueue.size)

        // Repeat ALL wraps to index 0 without duplicating items.
        val wrapped = QueueLogic.advance(st, RepeatMode.ALL, shuffle = false, fromCompletion = true)!!
        assertEquals("One", wrapped.currentTrack?.title)
        assertEquals(0, wrapped.userQueueIndex)
        assertEquals(5, wrapped.userQueue.size)
    }

    @Test
    fun two_tier_queue_jump_move_remove_clear_and_delete_preserve_invariants() {
        val a = track(1, "A")
        val b = track(2, "B")
        val c = track(3, "C")
        val q1 = track(4, "Q1")
        val q2 = track(5, "Q2")

        // Enqueue from empty starts immediately with the track inside userQueue.
        val (e1, started1) = QueueLogic.enqueue(PlaybackQueueState(), a)
        assertTrue(started1)
        assertEquals(listOf("A"), e1.userQueue.map { it.title })
        assertEquals(0, e1.userQueueIndex)

        val (e2, started2) = QueueLogic.enqueue(e1, b)
        assertFalse(started2)
        assertEquals(listOf("A", "B"), e2.userQueue.map { it.title })

        // Jump inside userQueue keeps earlier items intact.
        val jumped = QueueLogic.jumpToUserQueue(e2, 1)!!
        assertEquals("B", jumped.currentTrack?.title)
        assertEquals(listOf("A", "B"), jumped.userQueue.map { it.title })

        // Jump to upcoming context adds chosen track to userQueue and advances contextIndex.
        val ctx = QueueLogic.startContext(PlaybackQueueState(), "Album", listOf(a, b, c), 0)
        val jumpedCtx = QueueLogic.jumpToUpcomingContext(ctx, 1)!! // "C"
        assertEquals("C", jumpedCtx.currentTrack?.title)
        assertEquals(listOf("A", "C"), jumpedCtx.userQueue.map { it.title })
        assertEquals(emptyList<Track>(), jumpedCtx.upcomingContext)

        // Move active item updates userQueueIndex.
        var m = QueueLogic.enqueue(e2, c).first // [▶A, B, C]
        m = QueueLogic.moveUserQueueItem(m, 0, 2) // [B, C, ▶A]
        assertEquals(listOf("B", "C", "A"), m.userQueue.map { it.title })
        assertEquals(2, m.userQueueIndex)
        assertEquals("A", m.currentTrack?.title)

        // Remove non-current before current shifts index without interrupting playback.
        val (r1, removedCur1) = QueueLogic.removeUserQueueItem(m, 0)
        assertFalse(removedCur1)
        assertEquals(listOf("C", "A"), r1.userQueue.map { it.title })
        assertEquals(1, r1.userQueueIndex)

        // Remove active item with another queued item after it advances inside userQueue.
        var r = QueueLogic.startContext(PlaybackQueueState(), "Album", listOf(a, b, c), 0)
        r = QueueLogic.enqueue(r, q1).first
        r = QueueLogic.enqueue(r, q2).first
        // userQueue = [▶A, Q1, Q2], upcomingContext = [B, C]
        val (r2, removedCur2) = QueueLogic.removeUserQueueItem(r, 0)
        assertTrue(removedCur2)
        assertEquals(listOf("Q1", "Q2"), r2.userQueue.map { it.title })
        assertEquals(0, r2.userQueueIndex)
        assertEquals(listOf("B", "C"), r2.upcomingContext.map { it.title })

        // Remove active item at the end of userQueue pulls next from upcomingContext.
        val (r3, removedCur3) = QueueLogic.removeUserQueueItem(ctx, 0) // ctx: userQueue=[▶A], upcoming=[B, C]
        assertTrue(removedCur3)
        assertEquals(listOf("B"), r3.userQueue.map { it.title })
        assertEquals(0, r3.userQueueIndex)
        assertEquals(listOf("C"), r3.upcomingContext.map { it.title })

        // Clear userQueue empties userQueue while keeping context separate.
        val cleared = QueueLogic.clearUserQueue(r)
        assertTrue(cleared.userQueue.isEmpty())
        assertEquals(-1, cleared.userQueueIndex)
        assertEquals(listOf("B", "C"), cleared.upcomingContext.map { it.title })

        // Remove by path removes from both userQueue and contextTracks.
        val dup = PlaybackQueueState(
            userQueue = listOf(a, b, b),
            userQueueIndex = 2,
            contextName = "Album",
            contextTracks = listOf(a, b, c),
            contextIndex = 1,
        )
        val (cleaned, removedDupCur) = QueueLogic.removeByPath(dup, b.path)
        assertTrue(removedDupCur)
        assertEquals(listOf("A", "C"), cleaned.userQueue.map { it.title })
        assertEquals(1, cleaned.userQueueIndex)
        assertEquals("C", cleaned.currentTrack?.title)
        assertEquals(emptyList<Track>(), cleaned.upcomingContext)
    }

    @Test
    fun play_next_deduplicated_context_and_wysiwyg_shuffle_work() {
        val s1 = track(1, "S1")
        val s2 = track(2, "S2")
        val s3 = track(3, "S3")
        val s4 = track(4, "S4")
        val s5 = track(5, "S5")
        val q1 = track(10, "Q1")
        val q2 = track(11, "Q2")

        // Play next from empty starts immediately.
        val (pnEmpty, startedEmpty) = QueueLogic.playNext(PlaybackQueueState(), q1)
        assertTrue(startedEmpty)
        assertEquals(listOf("Q1"), pnEmpty.userQueue.map { it.title })

        // Start context [S1..S5] at S1, enqueue S3, then playNext S4:
        // Queue should be [▶S1, S4, S3], and Next from Music should hide S3 & S4 -> [S2, S5].
        var st = QueueLogic.startContext(PlaybackQueueState(), "Music", listOf(s1, s2, s3, s4, s5), 0)
        st = QueueLogic.enqueue(st, s3).first
        st = QueueLogic.playNext(st, s4).first
        assertEquals(listOf("S1", "S4", "S3"), st.userQueue.map { it.title })
        assertEquals(0, st.userQueueIndex)
        assertEquals(listOf("S2", "S5"), st.upcomingContext.map { it.title })

        // Removing S3 from Queue restores S3 into Next from Music.
        val (afterRemove, _) = QueueLogic.removeUserQueueItem(st, 2)
        assertEquals(listOf("S1", "S4"), afterRemove.userQueue.map { it.title })
        assertEquals(listOf("S2", "S3", "S5"), afterRemove.upcomingContext.map { it.title })

        // Advancing through [▶S1, S4, S3] keeps S4 & S3 hidden from Next from Music so they never play twice.
        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!! // S4
        assertEquals("S4", st.currentTrack?.title)
        assertEquals(listOf("S2", "S5"), st.upcomingContext.map { it.title })
        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!! // S3
        assertEquals("S3", st.currentTrack?.title)
        assertEquals(listOf("S2", "S5"), st.upcomingContext.map { it.title })
        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!! // S2
        assertEquals("S2", st.currentTrack?.title)
        assertEquals(listOf("S5"), st.upcomingContext.map { it.title })
        st = QueueLogic.advance(st, RepeatMode.OFF, shuffle = false, fromCompletion = true)!! // S5 (skips S3 & S4!)
        assertEquals("S5", st.currentTrack?.title)
        assertEquals(emptyList<Track>(), st.upcomingContext)

        // jumpToUpcomingContext resolves filtered offset cleanly (offset 1 = S5 when S3 & S4 are queued).
        var j = QueueLogic.startContext(PlaybackQueueState(), "Music", listOf(s1, s2, s3, s4, s5), 0)
        j = QueueLogic.enqueue(j, s3).first
        j = QueueLogic.enqueue(j, s4).first
        assertEquals(listOf("S2", "S5"), j.upcomingContext.map { it.title })
        j = QueueLogic.jumpToUpcomingContext(j, 1)!!
        assertEquals("S5", j.currentTrack?.title)
        assertEquals(emptyList<Track>(), j.upcomingContext)

        // WYSIWYG Shuffle ON shuffles upcoming userQueue and upcoming contextTracks in place,
        // keeping completed & active tracks fixed; Shuffle OFF restores unplayed context order.
        var sh = QueueLogic.startContext(PlaybackQueueState(), "Album", listOf(s1, s2, s3, s4, s5), 0)
        sh = QueueLogic.enqueue(sh, q1).first
        sh = QueueLogic.enqueue(sh, q2).first
        // userQueue=[▶S1, Q1, Q2], upcomingContext=[S2, S3, S4, S5]
        sh = QueueLogic.setShuffle(sh, enabled = true, shuffler = { it.reversed() })
        assertEquals(listOf("S1", "Q2", "Q1"), sh.userQueue.map { it.title })
        assertEquals(0, sh.userQueueIndex)
        assertEquals(listOf("S5", "S4", "S3", "S2"), sh.upcomingContext.map { it.title })

        // Turning Shuffle OFF restores original album order for unplayed context tracks.
        sh = QueueLogic.setShuffle(sh, enabled = false)
        assertEquals(listOf("S2", "S3", "S4", "S5"), sh.upcomingContext.map { it.title })
    }

    @Test
    fun audiobooks_separate_from_music_and_podcasts_and_sort_chapters_naturally() {
        val song = track(1, "Song 1", album = "Album")
        val pod = track(2, "Pod 1", album = "Show", isPodcast = true)
        val ch10 = track(3, "Chapter 10", artist = "Frank Herbert", folder = "Dune", dateAdded = 10L, isAudiobook = true)
        val ch2 = track(4, "Chapter 2", artist = "Frank Herbert", folder = "Dune", dateAdded = 20L, isAudiobook = true)
        val ch1 = track(5, "Chapter 1", artist = "Frank Herbert", folder = "Dune", dateAdded = 30L, isAudiobook = true, isListened = true)
        val loose = track(6, "Project Hail Mary", artist = "Andy Weir", folder = "Audiobooks", dateAdded = 50L, isAudiobook = true)
        val all = listOf(song, pod, ch10, ch2, ch1, loose)

        assertEquals(listOf(song), LibraryLogic.filterTracks(all, CategoryFilter.MUSIC, StatusFilter.ALL))
        assertEquals(listOf(pod), LibraryLogic.filterTracks(all, CategoryFilter.PODCASTS, StatusFilter.ALL))
        assertEquals(listOf(ch10, ch2, ch1, loose), LibraryLogic.filterTracks(all, CategoryFilter.AUDIOBOOKS, StatusFilter.ALL))
        assertEquals(listOf(song), LibraryLogic.groupByAlbums(all).flatMap { it.tracks })

        val books = LibraryLogic.groupByBooks(all)
        assertEquals(listOf("Project Hail Mary", "Dune"), books.map { it.title })
        assertEquals(listOf("Chapter 1", "Chapter 2", "Chapter 10"), books[1].tracks.map { it.title })
        assertEquals(2, books[1].unlistenedCount)
    }

    @Test
    fun songs_never_resume_and_time_left_and_upload_date_format_cleanly() {
        val song = track(1, "Repeat Song", durationMs = 200_000L, positionMs = 45_000L)
        assertFalse(song.supportsResume)
        assertFalse(song.inProgress)

        val pod = track(2, "Episode", durationMs = 1_200_000L, isPodcast = true, positionMs = 582_000L)
        assertTrue(pod.supportsResume)
        assertTrue(pod.inProgress)
        assertEquals("10 min 18 sec left", LibraryLogic.formatTimeLeft(pod.remainingMs))
        assertEquals("45 sec left", LibraryLogic.formatTimeLeft(45_000L))
        assertEquals("1 hr 12 min left", LibraryLogic.formatTimeLeft((3600 + 12 * 60 + 5) * 1000L))

        val nov28_2026 = AudioDateParser.parseDateString("2026-11-28")!!
        val now2026 = AudioDateParser.parseDateString("2026-12-02")!!.epochSec * 1000L
        assertEquals("Nov 28", LibraryLogic.formatUploadDate(nov28_2026.epochSec, nov28_2026.yearOnly, now2026))
        val may14_2024 = AudioDateParser.parseDateString("2024-05-14")!!
        assertEquals("May 14, 2024", LibraryLogic.formatUploadDate(may14_2024.epochSec, may14_2024.yearOnly, now2026))
        val year2021 = AudioDateParser.parseDateString("2021")!!
        assertTrue(year2021.yearOnly)
        assertEquals("2021", LibraryLogic.formatUploadDate(year2021.epochSec, year2021.yearOnly, now2026))
    }

    @Test
    fun audio_date_parser_reads_id3v24_tdrl_and_sorts_by_upload_date_not_download_date() {
        // Synthesize a minimal valid ID3v2.4 file with a TDRL frame "2025-07-04".
        val payload = byteArrayOf(3) + "2025-07-04".toByteArray(Charsets.UTF_8) // UTF-8 encoding byte + text
        val frame = ByteArrayOutputStream().apply {
            write("TDRL".toByteArray(Charsets.ISO_8859_1))
            write(byteArrayOf(0, 0, 0, payload.size.toByte())) // syncsafe size < 128
            write(byteArrayOf(0, 0)) // flags
            write(payload)
        }.toByteArray()
        val id3 = ByteArrayOutputStream().apply {
            write("ID3".toByteArray(Charsets.ISO_8859_1))
            write(byteArrayOf(4, 0, 0)) // v2.4.0, no flags
            write(byteArrayOf(0, 0, 0, frame.size.toByte())) // syncsafe tag size < 128
            write(frame)
            write(ByteArray(32)) // trailing audio bytes
        }.toByteArray()

        val tmp = Files.createTempFile("kompakt-date-test", ".mp3").toFile()
        try {
            tmp.writeBytes(id3)
            val parsed = AudioDateParser.parseFile(tmp)
            assertNotNull(parsed)
            assertFalse(parsed!!.yearOnly)
            val now2026 = AudioDateParser.parseDateString("2026-12-02")!!.epochSec * 1000L
            assertEquals("Jul 4, 2025", LibraryLogic.formatUploadDate(parsed.epochSec, parsed.yearOnly, now2026))
        } finally {
            tmp.delete()
        }

        // Upload date sort differs from download/date_added sort:
        val oldUploadDownloadedToday = track(1, "Old Ep", dateAdded = 900L, isPodcast = true)
            .copy(publishedAtSec = AudioDateParser.parseDateString("2024-01-10")!!.epochSec)
        val newUploadDownloadedYesterday = track(2, "New Ep", dateAdded = 500L, isPodcast = true)
            .copy(publishedAtSec = AudioDateParser.parseDateString("2026-11-30")!!.epochSec)
        assertEquals(
            listOf("New Ep", "Old Ep"),
            LibraryLogic.sortTracks(listOf(oldUploadDownloadedToday, newUploadDownloadedYesterday), SortOrder.NEWEST).map { it.title }
        )
        assertEquals(
            listOf("Old Ep", "New Ep"),
            LibraryLogic.sortTracks(listOf(oldUploadDownloadedToday, newUploadDownloadedYesterday), SortOrder.RECENTLY_ADDED).map { it.title }
        )
    }

    @Test
    fun padded_and_differently_cased_id3_artists_are_one_group() {
        val tracks = listOf(
            track(1, "Always with You", artist = "Nick Lewis"),
            track(2, "Bring the light", artist = "Nick Lewis                    "),
            track(3, "Kristie\'s Elephant", artist = "Nick Lewis "),
            track(4, "Madre", artist = "nick lewis"),
            track(5, "Other", artist = "Someone Else"),
        ).map { it.copy(artist = LibraryLogic.cleanTag(it.artist), title = LibraryLogic.cleanTag(it.title)) }
        val groups = LibraryLogic.groupByArtists(tracks)
        assertEquals(2, groups.size)
        val nick = groups.first { it.title.equals("Nick Lewis", ignoreCase = true) }
        assertEquals(4, nick.tracks.size)
        assertEquals("Nick Lewis", nick.title)
        assertEquals("4", nick.subtitle)
    }
}
