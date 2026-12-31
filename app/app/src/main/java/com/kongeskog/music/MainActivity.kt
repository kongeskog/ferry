package com.kongeskog.music

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import com.mudita.mmd.ThemeMMD
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    private lateinit var stateStore: TrackStateStore
    private lateinit var mediaLibrary: MediaLibrary
    private lateinit var radioStore: RadioStore
    private val playlistStore = PlaylistStore()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private var resumed by mutableStateOf(true)
    private var hasPermission by mutableStateOf(false)
    private var tracks by mutableStateOf<List<Track>>(emptyList())
    private var playlists by mutableStateOf<List<PlaylistModel>>(emptyList())
    private var musicSort by mutableStateOf(SortOrder.RECENTLY_ADDED)
    private var podcastSort by mutableStateOf(SortOrder.NEWEST)
    private var podcastStatus by mutableStateOf(StatusFilter.ALL)
    private var bookSort by mutableStateOf(SortOrder.TITLE_ASC)
    private var bookStatus by mutableStateOf(StatusFilter.ALL)
    private var radioStations by mutableStateOf<List<RadioStation>>(emptyList())

    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        hasPermission = granted
        if (granted) reloadAll()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Strings.init(applicationContext)
        stateStore = TrackStateStore(this)
        stateStore.exportSnapshot()
        mediaLibrary = MediaLibrary(this, stateStore)
        radioStore = RadioStore(this)
        reloadRadio()
        val prefs = getSharedPreferences("kompakt_music", Context.MODE_PRIVATE)
        musicSort = SortOrder.fromName(prefs.getString("music_sort", null))
        podcastSort = SortOrder.fromName(prefs.getString("podcast_sort", SortOrder.NEWEST.name))
        podcastStatus = StatusFilter.fromName(prefs.getString("podcast_status", prefs.getString("status_filter", null)))
        bookSort = SortOrder.fromName(prefs.getString("book_sort", SortOrder.TITLE_ASC.name))
        bookStatus = StatusFilter.fromName(prefs.getString("book_status", null))

        hasPermission = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.READ_EXTERNAL_STORAGE
        ) == PackageManager.PERMISSION_GRANTED

        if (hasPermission) {
            reloadAll()
        } else {
            permissionLauncher.launch(Manifest.permission.READ_EXTERNAL_STORAGE)
        }

        setContent {
            CompositionLocalProvider(LocalResumed provides resumed) {
                ThemeMMD {
                    MusicApp(
                        hasPermission = hasPermission,
                        canWriteFiles = playlistStore.canWrite(),
                        tracks = tracks,
                        playlists = playlists,
                        musicSort = musicSort,
                        podcastSort = podcastSort,
                        podcastStatus = podcastStatus,
                        bookSort = bookSort,
                        bookStatus = bookStatus,
                        radioStations = radioStations,
                        onPlayRadioStation = { station -> playRadio(station) },
                        onPlayRadioChannel = { channel -> playRadioChannel(channel) },
                        onKeepRadioChannel = { channel -> keepRadioChannel(channel) },
                        onForgetRadioStation = { station ->
                            radioStore.forget(station.id)
                            reloadRadio()
                        },
                        onKeepAddressStation = { name, streamUrl -> keepAddressStation(name, streamUrl) },
                        onRequestPermission = {
                            permissionLauncher.launch(Manifest.permission.READ_EXTERNAL_STORAGE)
                        },
                        onOpenAllFilesSettings = {
                            val intent = Intent(
                                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                Uri.parse("package:$packageName")
                            )
                            startActivity(intent)
                        },
                        onMusicSortChange = { next ->
                            musicSort = next
                            prefs.edit().putString("music_sort", next.name).apply()
                        },
                        onResetMusicSort = {
                            musicSort = SortOrder.RECENTLY_ADDED
                            prefs.edit().putString("music_sort", SortOrder.RECENTLY_ADDED.name).apply()
                        },
                        onPodcastSortChange = { next ->
                            podcastSort = next
                            prefs.edit().putString("podcast_sort", next.name).apply()
                        },
                        onPodcastStatusChange = { next ->
                            podcastStatus = next
                            prefs.edit().putString("podcast_status", next.name).apply()
                        },
                        onResetPodcastFilters = {
                            podcastStatus = StatusFilter.ALL
                            podcastSort = SortOrder.NEWEST
                            prefs.edit()
                                .putString("podcast_status", StatusFilter.ALL.name)
                                .putString("podcast_sort", SortOrder.NEWEST.name)
                                .apply()
                        },
                        onBookSortChange = { next ->
                            bookSort = next
                            prefs.edit().putString("book_sort", next.name).apply()
                        },
                        onBookStatusChange = { next ->
                            bookStatus = next
                            prefs.edit().putString("book_status", next.name).apply()
                        },
                        onResetBookFilters = {
                            bookStatus = StatusFilter.ALL
                            bookSort = SortOrder.TITLE_ASC
                            prefs.edit()
                                .putString("book_status", StatusFilter.ALL.name)
                                .putString("book_sort", SortOrder.TITLE_ASC.name)
                                .apply()
                        },
                        onRefresh = { reloadAll() },
                        onPlayContext = { contextName, list, idx ->
                            PlaybackController.playContext(this, contextName, list, idx)
                        },
                        onPlayNext = { track ->
                            PlaybackController.playNext(this, track)
                        },
                        onAddToQueue = { track ->
                            PlaybackController.addToQueue(this, track)
                        },
                        onToggleListened = { track ->
                            stateStore.setListened(track.path, !track.isListened)
                            reloadAll()
                        },
                        onResetProgress = { track ->
                            stateStore.savePosition(track.path, 0L, markListened = false)
                            reloadAll()
                        },
                        onDeleteTrack = { track ->
                            if (!track.isRadio) {
                                PlaybackController.onTrackDeleted(track.path)
                                if (mediaLibrary.deleteTrack(track, playlistStore)) {
                                    reloadAll()
                                }
                            }
                        },
                        onCreatePlaylist = { name, initialTracks ->
                            val created = playlistStore.createPlaylist(name, initialTracks)
                            if (created != null) reloadAll()
                            created?.name
                        },
                        onRenamePlaylist = { pl, newName ->
                            val renamed = playlistStore.renamePlaylist(pl, newName)
                            if (renamed != null) reloadAll()
                            renamed
                        },
                        onDeletePlaylist = { pl ->
                            if (playlistStore.deletePlaylist(pl)) reloadAll()
                        },
                        onAddTracksToPlaylist = { pl, toAdd ->
                            val byPath = tracks.associateBy { it.path }
                            if (playlistStore.addTracks(pl, toAdd, byPath)) reloadAll()
                        },
                        onSavePlaylistTracks = { pl, ordered ->
                            if (playlistStore.savePlaylist(pl, ordered)) reloadAll()
                        },
                    )
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        hasPermission = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.READ_EXTERNAL_STORAGE
        ) == PackageManager.PERMISSION_GRANTED
        if (hasPermission) {
            reloadAll()
        }
        reloadRadio()
    }

    override fun onPause() {
        resumed = false
        super.onPause()
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private fun reloadAll() {
        tracks = mediaLibrary.loadTracks()
        playlists = playlistStore.loadPlaylists()
        PlaybackController.refreshTrackMetadata(tracks.associateBy { it.path })
    }

    private fun reloadRadio() {
        scope.launch {
            radioStations = withContext(Dispatchers.IO) { radioStore.getAll() }
        }
    }

    private fun playRadioChannel(channel: RadioChannel) {
        scope.launch {
            val stream = channel.streamUrl
                ?: withContext(Dispatchers.IO) { RadioGarden.resolveStream(channel.id) }
                ?: return@launch
            playRadio(
                RadioStation(
                    id = channel.id,
                    title = channel.title,
                    place = channel.place,
                    country = channel.country,
                    streamUrl = stream,
                    keptAtMillis = System.currentTimeMillis(),
                )
            )
        }
    }

    private fun keepRadioChannel(channel: RadioChannel) {
        scope.launch {
            val stream = channel.streamUrl
                ?: withContext(Dispatchers.IO) { RadioGarden.resolveStream(channel.id) }
                ?: return@launch
            withContext(Dispatchers.IO) {
                radioStore.keep(
                    RadioStation(
                        id = channel.id,
                        title = channel.title,
                        place = channel.place,
                        country = channel.country,
                        streamUrl = stream,
                        keptAtMillis = System.currentTimeMillis(),
                    )
                )
            }
            reloadRadio()
        }
    }

    private fun keepAddressStation(name: String, streamUrl: String) {
        scope.launch {
            val host = runCatching { android.net.Uri.parse(streamUrl).host }.getOrNull().orEmpty()
            withContext(Dispatchers.IO) {
                radioStore.keep(
                    RadioStation(
                        id = "ADDRESS:$streamUrl",
                        title = name.trim().ifBlank { host.ifBlank { streamUrl } },
                        place = host,
                        country = "",
                        streamUrl = streamUrl,
                        keptAtMillis = System.currentTimeMillis(),
                    )
                )
            }
            reloadRadio()
        }
    }

    private fun playRadio(station: RadioStation) {
        val track = Track(
            id = station.id.hashCode().toLong(),
            title = station.title,
            artist = station.place.ifBlank { station.country }.ifBlank { "Radio" },
            album = "Radio",
            durationMs = 0L,
            path = "radio:${station.id}",
            dateAddedSec = station.keptAtMillis / 1000L,
            folder = "Radio",
            isPodcast = false,
            streamUrl = station.streamUrl,
            isRadio = true,
        )
        PlaybackController.playContext(this, "Radio", listOf(track), 0)
    }
}
