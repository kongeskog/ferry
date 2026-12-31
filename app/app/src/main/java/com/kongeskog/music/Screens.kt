@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.kongeskog.music

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.MenuBook
import androidx.compose.material.icons.automirrored.filled.PlaylistAdd
import androidx.compose.material.icons.automirrored.filled.PlaylistPlay
import androidx.compose.material.icons.automirrored.filled.QueueMusic
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.DriveFileRenameOutline
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.MusicNote
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.PlaylistRemove
import androidx.compose.material.icons.filled.Podcasts
import androidx.compose.material.icons.filled.Radio
import androidx.compose.material.icons.filled.RadioButtonUnchecked
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mudita.mmd.components.checkbox.CheckboxMMD
import com.mudita.mmd.components.radio_button.RadioButtonMMD
import com.mudita.mmd.components.switcher.SwitchMMD
import com.mudita.mmd.components.tabs.PrimaryTabRowMMD
import com.mudita.mmd.components.tabs.TabMMD
import com.mudita.mmd.components.text.TextMMD
import com.mudita.mmd.components.text_field.TextFieldMMD

private enum class MainTab(val label: Int) {
    MUSIC(R.string.tab_music),
    PODCASTS(R.string.tab_podcasts),
    AUDIOBOOKS(R.string.tab_books),
    PLAYLISTS(R.string.tab_playlists),
    RADIO(R.string.tab_radio),
}

private enum class MusicSubTab(val label: Int) {
    SONGS(R.string.subtab_songs),
    ARTISTS(R.string.subtab_artists),
    ALBUMS(R.string.subtab_albums),
}

private enum class PodcastSubTab(val label: Int) {
    EPISODES(R.string.subtab_episodes),
    SHOWS(R.string.subtab_shows),
}

private enum class AudiobookSubTab(val label: Int) {
    BOOKS(R.string.subtab_books),
    FILES(R.string.subtab_files),
}

private enum class GroupKind {
    SHOWS,
    BOOKS,
    ARTISTS,
    ALBUMS,
}

private val MusicSortOptions = listOf(
    SortOrder.RECENTLY_ADDED,
    SortOrder.NEWEST,
    SortOrder.TITLE_ASC,
    SortOrder.TITLE_DESC,
    SortOrder.ARTIST_ASC,
    SortOrder.DURATION_DESC,
)

private sealed interface Screen {
    data object Home : Screen
    data object NowPlaying : Screen
    data object Queue : Screen
    data object Search : Screen
    data object MusicSort : Screen
    data object PodcastFilterSort : Screen
    data object BookFilterSort : Screen
    data class GroupDetail(val kind: GroupKind, val title: String) : Screen
    data class PlaylistDetail(val name: String) : Screen
    data class TrackActions(val path: String, val queueIndex: Int? = null) : Screen
    data class PickPlaylist(val trackPaths: List<String>, val subtitle: String) : Screen
    data class AddTracksToPlaylist(val playlistName: String) : Screen
    data object CreatePlaylist : Screen
    data class RenamePlaylist(val playlistName: String) : Screen
    data class ConfirmDeleteTrack(val path: String) : Screen
    data class ConfirmDeletePlaylist(val playlistName: String) : Screen
    data object ConfirmClearQueue : Screen
    data object NeedWriteAccess : Screen
}

@Composable
fun MusicApp(
    hasPermission: Boolean,
    canWriteFiles: Boolean,
    tracks: List<Track>,
    playlists: List<PlaylistModel>,
    musicSort: SortOrder,
    podcastSort: SortOrder,
    podcastStatus: StatusFilter,
    bookSort: SortOrder,
    bookStatus: StatusFilter,
    radioStations: List<RadioStation>,
    onPlayRadioStation: (RadioStation) -> Unit,
    onPlayRadioChannel: (RadioChannel) -> Unit,
    onKeepRadioChannel: (RadioChannel) -> Unit,
    onForgetRadioStation: (RadioStation) -> Unit,
    onKeepAddressStation: (String, String) -> Unit,
    onRequestPermission: () -> Unit,
    onOpenAllFilesSettings: () -> Unit,
    onMusicSortChange: (SortOrder) -> Unit,
    onResetMusicSort: () -> Unit,
    onPodcastSortChange: (SortOrder) -> Unit,
    onPodcastStatusChange: (StatusFilter) -> Unit,
    onResetPodcastFilters: () -> Unit,
    onBookSortChange: (SortOrder) -> Unit,
    onBookStatusChange: (StatusFilter) -> Unit,
    onResetBookFilters: () -> Unit,
    onRefresh: () -> Unit,
    onPlayContext: (String, List<Track>, Int) -> Unit,
    onPlayNext: (Track) -> Unit,
    onAddToQueue: (Track) -> Unit,
    onToggleListened: (Track) -> Unit,
    onResetProgress: (Track) -> Unit,
    onDeleteTrack: (Track) -> Unit,
    onCreatePlaylist: (String, List<Track>) -> String?,
    onRenamePlaylist: (PlaylistModel, String) -> String?,
    onDeletePlaylist: (PlaylistModel) -> Unit,
    onAddTracksToPlaylist: (PlaylistModel, List<Track>) -> Unit,
    onSavePlaylistTracks: (PlaylistModel, List<Track>) -> Unit,
) {
    val musicLabel = stringResource(R.string.music)
    val podcastsLabel = stringResource(R.string.podcasts)
    val audiobooksLabel = stringResource(R.string.audiobooks)
    val searchLabel = stringResource(R.string.search)

    if (!hasPermission) {
        Column(Modifier.fillMaxSize().background(Color.White)) {
            AppBar("Ferry")
            EmptyNote(
                stringResource(R.string.permission_message),
                action = stringResource(R.string.allow_access),
                onAction = onRequestPermission,
            )
        }
        return
    }

    val playback by PlaybackController.state.collectAsState()
    LaunchedEffect(playback.stateVersion) {
        if (playback.stateVersion > 0L) onRefresh()
    }

    var tab by remember { mutableStateOf(MainTab.MUSIC) }
    var musicSubTab by remember { mutableStateOf(MusicSubTab.SONGS) }
    var podcastSubTab by remember { mutableStateOf(PodcastSubTab.EPISODES) }
    var bookSubTab by remember { mutableStateOf(AudiobookSubTab.BOOKS) }
    val stack = remember { mutableStateListOf<Screen>(Screen.Home) }
    fun push(screen: Screen) { stack.add(screen) }
    fun pop() { if (stack.size > 1) stack.removeAt(stack.lastIndex) }

    // Preserved scroll state per top-level list.
    val songsListState = rememberLazyListState()
    val artistsListState = rememberLazyListState()
    val albumsListState = rememberLazyListState()
    val episodesListState = rememberLazyListState()
    val showsListState = rememberLazyListState()
    val booksListState = rememberLazyListState()
    val bookFilesListState = rememberLazyListState()
    val playlistsListState = rememberLazyListState()

    val tracksByPath = remember(tracks) { tracks.associateBy { it.path } }
    val current = stack.last()
    BackHandler(enabled = stack.size > 1) { pop() }

    // Full-screen push screens (zero dim scrims, zero floating modals, instant e-ink redraw).
    when (current) {
        Screen.NowPlaying -> {
            if (playback.currentTrack == null) {
                pop()
            } else {
                NowPlayingScreen(
                    playback = playback,
                    onBack = { pop() },
                    onOpenQueue = { push(Screen.Queue) },
                    onToggleListened = onToggleListened,
                    onAddToPlaylist = { t ->
                        if (canWriteFiles) push(Screen.PickPlaylist(listOf(t.path), t.title))
                        else push(Screen.NeedWriteAccess)
                    },
                    onDelete = { t ->
                        if (canWriteFiles) push(Screen.ConfirmDeleteTrack(t.path))
                        else push(Screen.NeedWriteAccess)
                    },
                )
            }
            return
        }
        Screen.Queue -> {
            fun openNowPlayingFromQueue() {
                if (stack.size >= 2 && stack[stack.lastIndex - 1] == Screen.NowPlaying) {
                    pop()
                } else {
                    stack[stack.lastIndex] = Screen.NowPlaying
                }
            }
            val queuePaths = playback.userQueue.map { it.path }.distinct()
            val queueLabel = if (queuePaths.size == 1) {
                stringResource(R.string.queue_one_track)
            } else {
                stringResource(R.string.queue_many_tracks, queuePaths.size)
            }
            QueueScreen(
                playback = playback,
                onBack = { pop() },
                onSelectQueue = { idx ->
                    PlaybackController.jumpToUserQueue(idx)
                    openNowPlayingFromQueue()
                },
                onSelectUpcoming = { offset ->
                    PlaybackController.jumpToUpcomingContext(offset)
                    openNowPlayingFromQueue()
                },
                onQueueTrackActions = { idx, t -> push(Screen.TrackActions(t.path, queueIndex = idx)) },
                onUpcomingTrackActions = { t -> push(Screen.TrackActions(t.path)) },
                onSaveQueue = {
                    if (canWriteFiles) {
                        if (queuePaths.isNotEmpty()) {
                            push(Screen.PickPlaylist(queuePaths, queueLabel))
                        }
                    } else {
                        push(Screen.NeedWriteAccess)
                    }
                },
                onRequestClearQueue = { push(Screen.ConfirmClearQueue) },
            )
            return
        }
        Screen.Search -> {
            SearchScreen(
                tracks = tracks,
                currentPath = playback.currentTrack?.path,
                onBack = { pop() },
                onPlay = { list, idx ->
                    val alreadyPlaying = list.getOrNull(idx)?.path == playback.currentTrack?.path && playback.isPlaying
                    onPlayContext(searchLabel, list, idx)
                    if (alreadyPlaying) push(Screen.NowPlaying)
                },
                onTrackActions = { t -> push(Screen.TrackActions(t.path)) },
            )
            return
        }
        Screen.MusicSort -> {
            FilterSortScreen(
                title = stringResource(R.string.sort_music),
                status = null,
                sort = musicSort,
                sortOptions = MusicSortOptions,
                onStatusChange = {},
                onSortChange = onMusicSortChange,
                onReset = onResetMusicSort,
                onBack = { pop() },
            )
            return
        }
        Screen.PodcastFilterSort -> {
            FilterSortScreen(
                title = stringResource(R.string.filter_sort),
                status = podcastStatus,
                sort = podcastSort,
                sortOptions = SortOrder.entries,
                onStatusChange = onPodcastStatusChange,
                onSortChange = onPodcastSortChange,
                onReset = onResetPodcastFilters,
                onBack = { pop() },
            )
            return
        }
        Screen.BookFilterSort -> {
            FilterSortScreen(
                title = stringResource(R.string.filter_sort),
                status = bookStatus,
                sort = bookSort,
                sortOptions = SortOrder.entries,
                onStatusChange = onBookStatusChange,
                onSortChange = onBookSortChange,
                onReset = onResetBookFilters,
                onBack = { pop() },
            )
            return
        }
        is Screen.TrackActions -> {
            val qIdx = current.queueIndex
            val track = tracksByPath[current.path] ?: qIdx?.let { playback.userQueue.getOrNull(it) }
            if (track == null) {
                pop()
            } else {
                TrackActionsScreen(
                    track = track,
                    onBack = { pop() },
                    onPlayNext = if (qIdx == null) {
                        {
                            onPlayNext(track)
                            pop()
                        }
                    } else null,
                    onAddToQueue = if (qIdx == null) {
                        {
                            onAddToQueue(track)
                            pop()
                        }
                    } else null,
                    onRemoveFromQueue = if (qIdx != null) {
                        {
                            val resolvedIdx = if (playback.userQueue.getOrNull(qIdx)?.path == track.path) {
                                qIdx
                            } else {
                                playback.userQueue.indexOfFirst { it.path == track.path }
                            }
                            if (resolvedIdx >= 0) {
                                PlaybackController.removeUserQueueItem(resolvedIdx)
                            }
                            pop()
                        }
                    } else null,
                    onSaveToPlaylist = {
                        if (canWriteFiles) push(Screen.PickPlaylist(listOf(track.path), track.title))
                        else push(Screen.NeedWriteAccess)
                    },
                    onToggleListened = { onToggleListened(track) },
                    onDelete = {
                        if (canWriteFiles) push(Screen.ConfirmDeleteTrack(track.path))
                        else push(Screen.NeedWriteAccess)
                    },
                )
            }
            return
        }
        is Screen.PickPlaylist -> {
            val targets = current.trackPaths.mapNotNull { tracksByPath[it] }
            if (targets.isEmpty()) {
                pop()
            } else {
                PickPlaylistScreen(
                    subtitle = current.subtitle,
                    targetPaths = targets.map { it.path }.toSet(),
                    playlists = playlists,
                    onBack = { pop() },
                    onPick = { pl ->
                        onAddTracksToPlaylist(pl, targets)
                        pop()
                    },
                    onCreateAndAdd = { name ->
                        onCreatePlaylist(name, targets)
                        pop()
                    },
                )
            }
            return
        }
        is Screen.AddTracksToPlaylist -> {
            val pl = playlists.firstOrNull { it.name == current.playlistName }
            if (pl == null) {
                pop()
            } else {
                AddTracksScreen(
                    playlist = pl,
                    allTracks = tracks,
                    onBack = { pop() },
                    onConfirm = { selected ->
                        onAddTracksToPlaylist(pl, selected)
                        pop()
                    },
                )
            }
            return
        }
        Screen.CreatePlaylist -> {
            TextEntryScreen(
                title = stringResource(R.string.new_playlist),
                initial = "",
                actionLabel = stringResource(R.string.create),
                onBack = { pop() },
                onSubmit = { name ->
                    val created = onCreatePlaylist(name, emptyList())
                    pop()
                    if (created != null) push(Screen.PlaylistDetail(created))
                },
            )
            return
        }
        is Screen.RenamePlaylist -> {
            val pl = playlists.firstOrNull { it.name == current.playlistName }
            if (pl == null) {
                pop()
            } else {
                TextEntryScreen(
                    title = stringResource(R.string.rename_playlist),
                    initial = pl.name,
                    actionLabel = stringResource(R.string.save),
                    onBack = { pop() },
                    onSubmit = { newName ->
                        val renamed = onRenamePlaylist(pl, newName)
                        pop()
                        if (renamed != null && stack.lastOrNull() is Screen.PlaylistDetail) {
                            stack[stack.lastIndex] = Screen.PlaylistDetail(renamed)
                        }
                    },
                )
            }
            return
        }
        is Screen.ConfirmDeleteTrack -> {
            val track = tracksByPath[current.path]
            if (track == null) {
                pop()
            } else {
                ConfirmScreen(
                    title = stringResource(R.string.delete_file),
                    message = stringResource(R.string.delete_file_message, track.title),
                    actionLabel = stringResource(R.string.delete),
                    onBack = { pop() },
                    onConfirm = {
                        onDeleteTrack(track)
                        // Pop both ConfirmDeleteTrack and TrackActions if came from TrackActions.
                        pop()
                        if (stack.lastOrNull() is Screen.TrackActions) pop()
                    },
                )
            }
            return
        }
        is Screen.ConfirmDeletePlaylist -> {
            val pl = playlists.firstOrNull { it.name == current.playlistName }
            if (pl == null) {
                pop()
            } else {
                ConfirmScreen(
                    title = stringResource(R.string.delete_playlist),
                    message = stringResource(R.string.delete_playlist_message, pl.name),
                    actionLabel = stringResource(R.string.delete),
                    onBack = { pop() },
                    onConfirm = {
                        onDeletePlaylist(pl)
                        pop()
                        if (stack.lastOrNull() is Screen.PlaylistDetail) pop()
                    },
                )
            }
            return
        }
        Screen.ConfirmClearQueue -> {
            ConfirmScreen(
                title = stringResource(R.string.clear_queue),
                message = stringResource(R.string.clear_queue_message, playback.userQueue.size),
                actionLabel = stringResource(R.string.clear),
                onBack = { pop() },
                onConfirm = {
                    PlaybackController.clearUserQueue()
                    pop()
                },
            )
            return
        }
        Screen.NeedWriteAccess -> {
            Column(Modifier.fillMaxSize().background(Color.White)) {
                AppBar(stringResource(R.string.file_access), onBack = { pop() })
                EmptyNote(
                    stringResource(R.string.file_access_message),
                    action = stringResource(R.string.open_settings),
                    onAction = {
                        pop()
                        onOpenAllFilesSettings()
                    },
                )
            }
            return
        }
        else -> Unit
    }

    // Main scaffolded shell (Home tabs, GroupDetail, PlaylistDetail) with persistent MiniPlayer + BottomNav.
    Column(Modifier.fillMaxSize().background(Color.White)) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when (current) {
                is Screen.GroupDetail -> {
                    val groups = remember(tracks, current.kind) {
                        when (current.kind) {
                            GroupKind.SHOWS -> LibraryLogic.groupByShows(tracks)
                            GroupKind.BOOKS -> LibraryLogic.groupByBooks(tracks)
                            GroupKind.ARTISTS -> LibraryLogic.groupByArtists(tracks)
                            GroupKind.ALBUMS -> LibraryLogic.groupByAlbums(tracks)
                        }
                    }
                    val group = groups.firstOrNull { it.title == current.title }
                    if (group == null) {
                        pop()
                    } else {
                        CollectionScreen(
                            title = group.title,
                            subtitle = group.subtitle,
                            tracks = group.tracks,
                            currentPath = playback.currentTrack?.path,
                            onBack = { pop() },
                            onPlay = { idx ->
                                val alreadyPlaying = group.tracks.getOrNull(idx)?.path == playback.currentTrack?.path && playback.isPlaying
                                onPlayContext(group.title, group.tracks, idx)
                                if (alreadyPlaying) push(Screen.NowPlaying)
                            },
                            onSaveAsPlaylist = {
                                if (!canWriteFiles) {
                                    push(Screen.NeedWriteAccess)
                                } else {
                                    val created = onCreatePlaylist(group.title, group.tracks)
                                    if (created != null) push(Screen.PlaylistDetail(created))
                                }
                            },
                            onToggleListened = onToggleListened,
                            onTrackActions = { t -> push(Screen.TrackActions(t.path)) },
                            onDeleteTrack = { t ->
                                if (canWriteFiles) push(Screen.ConfirmDeleteTrack(t.path))
                                else push(Screen.NeedWriteAccess)
                            },
                        )
                    }
                }
                is Screen.PlaylistDetail -> {
                    val pl = playlists.firstOrNull { it.name == current.name }
                    if (pl == null) {
                        pop()
                    } else {
                        val plTracks = remember(pl, tracksByPath) {
                            pl.trackPaths.mapNotNull { tracksByPath[it] }
                        }
                        PlaylistDetailScreen(
                            playlist = pl,
                            tracks = plTracks,
                            currentPath = playback.currentTrack?.path,
                            canWriteFiles = canWriteFiles,
                            onBack = { pop() },
                            onNeedWriteAccess = { push(Screen.NeedWriteAccess) },
                            onPlay = { idx ->
                                val alreadyPlaying = plTracks.getOrNull(idx)?.path == playback.currentTrack?.path && playback.isPlaying
                                onPlayContext(pl.name, plTracks, idx)
                                if (alreadyPlaying) push(Screen.NowPlaying)
                            },
                            onTrackActions = { t -> push(Screen.TrackActions(t.path)) },
                            onAddTracks = { push(Screen.AddTracksToPlaylist(pl.name)) },
                            onRename = { push(Screen.RenamePlaylist(pl.name)) },
                            onDelete = { push(Screen.ConfirmDeletePlaylist(pl.name)) },
                            onSaveOrder = { ordered -> onSavePlaylistTracks(pl, ordered) },
                        )
                    }
                }
                Screen.Home -> when (tab) {
                    MainTab.MUSIC -> MusicTabScreen(
                        tracks = tracks,
                        subTab = musicSubTab,
                        onSubTabChange = { musicSubTab = it },
                        sort = musicSort,
                        songsState = songsListState,
                        artistsState = artistsListState,
                        albumsState = albumsListState,
                        currentPath = playback.currentTrack?.path,
                        onSearch = { push(Screen.Search) },
                        onSort = { push(Screen.MusicSort) },
                        onPlay = { list, idx ->
                            val alreadyPlaying = list.getOrNull(idx)?.path == playback.currentTrack?.path && playback.isPlaying
                            onPlayContext(musicLabel, list, idx)
                            if (alreadyPlaying) push(Screen.NowPlaying)
                        },
                        onOpenGroup = { kind, title -> push(Screen.GroupDetail(kind, title)) },
                        onToggleListened = onToggleListened,
                        onTrackActions = { t -> push(Screen.TrackActions(t.path)) },
                        onDeleteTrack = { t ->
                            if (canWriteFiles) push(Screen.ConfirmDeleteTrack(t.path))
                            else push(Screen.NeedWriteAccess)
                        },
                    )
                    MainTab.PODCASTS -> PodcastsTabScreen(
                        tracks = tracks,
                        subTab = podcastSubTab,
                        onSubTabChange = { podcastSubTab = it },
                        status = podcastStatus,
                        sort = podcastSort,
                        episodesState = episodesListState,
                        showsState = showsListState,
                        currentPath = playback.currentTrack?.path,
                        onSearch = { push(Screen.Search) },
                        onFilterSort = { push(Screen.PodcastFilterSort) },
                        onPlay = { list, idx ->
                            val alreadyPlaying = list.getOrNull(idx)?.path == playback.currentTrack?.path && playback.isPlaying
                            onPlayContext(podcastsLabel, list, idx)
                            if (alreadyPlaying) push(Screen.NowPlaying)
                        },
                        onOpenShow = { title -> push(Screen.GroupDetail(GroupKind.SHOWS, title)) },
                        onToggleListened = onToggleListened,
                        onTrackActions = { t -> push(Screen.TrackActions(t.path)) },
                        onDeleteTrack = { t ->
                            if (canWriteFiles) push(Screen.ConfirmDeleteTrack(t.path))
                            else push(Screen.NeedWriteAccess)
                        },
                    )
                    MainTab.AUDIOBOOKS -> AudiobooksTabScreen(
                        tracks = tracks,
                        subTab = bookSubTab,
                        onSubTabChange = { bookSubTab = it },
                        status = bookStatus,
                        sort = bookSort,
                        booksState = booksListState,
                        filesState = bookFilesListState,
                        currentPath = playback.currentTrack?.path,
                        onSearch = { push(Screen.Search) },
                        onFilterSort = { push(Screen.BookFilterSort) },
                        onPlay = { contextName, list, idx ->
                            val alreadyPlaying = list.getOrNull(idx)?.path == playback.currentTrack?.path && playback.isPlaying
                            onPlayContext(contextName, list, idx)
                            if (alreadyPlaying) push(Screen.NowPlaying)
                        },
                        onOpenBook = { title -> push(Screen.GroupDetail(GroupKind.BOOKS, title)) },
                        onToggleListened = onToggleListened,
                        onTrackActions = { t -> push(Screen.TrackActions(t.path)) },
                        onDeleteTrack = { t ->
                            if (canWriteFiles) push(Screen.ConfirmDeleteTrack(t.path))
                            else push(Screen.NeedWriteAccess)
                        },
                    )
                    MainTab.RADIO -> RadioTabScreen(
                        keptStations = radioStations,
                        onPlayStation = onPlayRadioStation,
                        onPlayChannel = onPlayRadioChannel,
                        onKeepChannel = onKeepRadioChannel,
                        onForgetStation = onForgetRadioStation,
                        onKeepAddressStation = onKeepAddressStation,
                    )
                    MainTab.PLAYLISTS -> PlaylistsTabScreen(
                        playlists = playlists,
                        tracksByPath = tracksByPath,
                        listState = playlistsListState,
                        onCreate = {
                            if (canWriteFiles) push(Screen.CreatePlaylist)
                            else push(Screen.NeedWriteAccess)
                        },
                        onOpen = { name -> push(Screen.PlaylistDetail(name)) },
                    )
                }
                else -> Unit
            }
        }

        // Mini-player bar + persistent 3-tab bottom bar (single crisp 2px structural rule each)
        val playingTrack = playback.currentTrack
        if (playingTrack != null) {
            SolidRule()
            MiniPlayerBar(
                track = playingTrack,
                isPlaying = playback.isPlaying,
                positionMs = playback.positionMs,
                durationMs = playback.durationMs,
                queueCount = playback.userQueue.size,
                onOpen = { push(Screen.NowPlaying) },
                onOpenQueue = { push(Screen.Queue) },
                onTogglePlay = { PlaybackController.togglePlayPause() },
            )
        }
        SolidRule()
        BottomNavBar {
            BottomNavItem(
                selected = (tab == MainTab.MUSIC && current == Screen.Home) ||
                    (current is Screen.GroupDetail && (current.kind == GroupKind.ARTISTS || current.kind == GroupKind.ALBUMS)),
                onClick = {
                    tab = MainTab.MUSIC
                    stack.clear()
                    stack.add(Screen.Home)
                },
                icon = Icons.Filled.MusicNote,
                label = musicLabel,
            )
            BottomNavItem(
                selected = (tab == MainTab.PODCASTS && current == Screen.Home) ||
                    (current is Screen.GroupDetail && current.kind == GroupKind.SHOWS),
                onClick = {
                    tab = MainTab.PODCASTS
                    stack.clear()
                    stack.add(Screen.Home)
                },
                icon = Icons.Filled.Podcasts,
                label = podcastsLabel,
            )
            BottomNavItem(
                selected = (tab == MainTab.AUDIOBOOKS && current == Screen.Home) ||
                    (current is Screen.GroupDetail && current.kind == GroupKind.BOOKS),
                onClick = {
                    tab = MainTab.AUDIOBOOKS
                    stack.clear()
                    stack.add(Screen.Home)
                },
                icon = Icons.AutoMirrored.Filled.MenuBook,
                label = audiobooksLabel,
            )
            BottomNavItem(
                selected = (tab == MainTab.PLAYLISTS && current == Screen.Home) ||
                    current is Screen.PlaylistDetail,
                onClick = {
                    tab = MainTab.PLAYLISTS
                    stack.clear()
                    stack.add(Screen.Home)
                },
                icon = Icons.AutoMirrored.Filled.QueueMusic,
                label = stringResource(R.string.tab_playlists),
            )
            BottomNavItem(
                selected = tab == MainTab.RADIO && current == Screen.Home,
                onClick = {
                    tab = MainTab.RADIO
                    stack.clear()
                    stack.add(Screen.Home)
                },
                icon = Icons.Filled.Radio,
                label = stringResource(R.string.tab_radio),
            )
        }
    }
}

/* ---- Tab 1: Music (Songs | Artists | Albums) ------------------------------- */

@Composable
private fun MusicTabScreen(
    tracks: List<Track>,
    subTab: MusicSubTab,
    onSubTabChange: (MusicSubTab) -> Unit,
    sort: SortOrder,
    songsState: LazyListState,
    artistsState: LazyListState,
    albumsState: LazyListState,
    currentPath: String?,
    onSearch: () -> Unit,
    onSort: () -> Unit,
    onPlay: (List<Track>, Int) -> Unit,
    onOpenGroup: (GroupKind, String) -> Unit,
    onToggleListened: (Track) -> Unit,
    onTrackActions: (Track) -> Unit,
    onDeleteTrack: (Track) -> Unit,
) {
    val songs = remember(tracks, sort) {
        LibraryLogic.sortTracks(tracks.filter { it.isMusic }, sort)
    }
    val groups = remember(tracks, subTab) {
        when (subTab) {
            MusicSubTab.SONGS -> emptyList()
            MusicSubTab.ARTISTS -> LibraryLogic.groupByArtists(tracks)
            MusicSubTab.ALBUMS -> LibraryLogic.groupByAlbums(tracks)
        }
    }
    var editing by remember { mutableStateOf(false) }
    if (subTab != MusicSubTab.SONGS || songs.isEmpty()) editing = false
    BackHandler(editing) { editing = false }

    Column(Modifier.fillMaxSize()) {
        AppBar(if (editing) stringResource(R.string.edit) else stringResource(R.string.music), showRule = false) {
            if (editing) {
                IconButton(onClick = { editing = false }) { Icon(Icons.Filled.Check, stringResource(R.string.done)) }
            } else {
                IconButton(onClick = onSearch) { Icon(Icons.Filled.Search, stringResource(R.string.search)) }
                if (subTab == MusicSubTab.SONGS) {
                    IconButton(onClick = onSort) { Icon(Icons.Filled.Tune, stringResource(R.string.sort)) }
                    if (songs.isNotEmpty()) {
                        IconButton(onClick = { editing = true }) { Icon(Icons.Filled.Edit, stringResource(R.string.edit)) }
                    }
                }
            }
        }
        PrimaryTabRowMMD(
            selectedTabIndex = subTab.ordinal,
            divider = { SolidRule() },
        ) {
            MusicSubTab.entries.forEach { t ->
                TabMMD(
                    selected = t == subTab,
                    onClick = {
                        editing = false
                        onSubTabChange(t)
                    },
                    text = {
                        TextMMD(
                            stringResource(t.label),
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = if (t == subTab) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 1,
                        )
                    },
                )
            }
        }

        when (subTab) {
            MusicSubTab.SONGS -> {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(
                            enabled = !editing,
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = onSort,
                        )
                        .padding(horizontal = Gutter, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextMMD(
                        if (editing) stringResource(R.string.tap_actions_delete) else "${stringResource(sort.label)} · ${songs.size}",
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                DottedDivider(inset = 0.dp)

                if (songs.isEmpty()) {
                    EmptyNote(stringResource(R.string.no_music_yet))
                    return
                }

                ScrollList(Modifier.weight(1f), songsState) {
                    itemsIndexed(songs, key = { _, t -> t.path }) { idx, track ->
                        if (editing) {
                            EditLibraryRow(
                                track = track,
                                onToggleListened = { onToggleListened(track) },
                                onActions = { onTrackActions(track) },
                                onDelete = { onDeleteTrack(track) },
                            )
                        } else {
                            CleanTrackRow(
                                track = track,
                                playing = track.path == currentPath,
                                onClick = { onPlay(songs, idx) },
                                onLongClick = { onTrackActions(track) },
                            )
                        }
                        DottedDivider()
                    }
                }
            }
            MusicSubTab.ARTISTS, MusicSubTab.ALBUMS -> {
                val groupKind = if (subTab == MusicSubTab.ARTISTS) GroupKind.ARTISTS else GroupKind.ALBUMS
                val listState = if (subTab == MusicSubTab.ARTISTS) artistsState else albumsState
                if (groups.isEmpty()) {
                    EmptyNote(if (subTab == MusicSubTab.ARTISTS) stringResource(R.string.no_artists_yet) else stringResource(R.string.no_albums_yet))
                    return
                }
                GroupList(
                    groups = groups,
                    listState = listState,
                    modifier = Modifier.weight(1f),
                    onOpen = { title -> onOpenGroup(groupKind, title) },
                )
            }
        }
    }
}

/* ---- Tab 2: Podcasts (Episodes | Shows) ------------------------------------ */

@Composable
private fun PodcastsTabScreen(
    tracks: List<Track>,
    subTab: PodcastSubTab,
    onSubTabChange: (PodcastSubTab) -> Unit,
    status: StatusFilter,
    sort: SortOrder,
    episodesState: LazyListState,
    showsState: LazyListState,
    currentPath: String?,
    onSearch: () -> Unit,
    onFilterSort: () -> Unit,
    onPlay: (List<Track>, Int) -> Unit,
    onOpenShow: (String) -> Unit,
    onToggleListened: (Track) -> Unit,
    onTrackActions: (Track) -> Unit,
    onDeleteTrack: (Track) -> Unit,
) {
    val episodes = remember(tracks, status, sort) {
        LibraryLogic.sortTracks(
            LibraryLogic.filterTracks(tracks, CategoryFilter.PODCASTS, status),
            sort,
        )
    }
    val shows = remember(tracks) { LibraryLogic.groupByShows(tracks) }
    var editing by remember { mutableStateOf(false) }
    if (subTab != PodcastSubTab.EPISODES || episodes.isEmpty()) editing = false
    BackHandler(editing) { editing = false }

    val summary = listOfNotNull(
        if (status != StatusFilter.ALL) stringResource(status.label) else null,
        stringResource(sort.label),
        "${episodes.size}",
    ).joinToString(" · ")

    Column(Modifier.fillMaxSize()) {
        AppBar(if (editing) stringResource(R.string.edit) else stringResource(R.string.podcasts), showRule = false) {
            if (editing) {
                IconButton(onClick = { editing = false }) { Icon(Icons.Filled.Check, stringResource(R.string.done)) }
            } else {
                IconButton(onClick = onSearch) { Icon(Icons.Filled.Search, stringResource(R.string.search)) }
                if (subTab == PodcastSubTab.EPISODES) {
                    IconButton(onClick = onFilterSort) { Icon(Icons.Filled.Tune, stringResource(R.string.filter_and_sort)) }
                    if (episodes.isNotEmpty()) {
                        IconButton(onClick = { editing = true }) { Icon(Icons.Filled.Edit, stringResource(R.string.edit)) }
                    }
                }
            }
        }
        PrimaryTabRowMMD(
            selectedTabIndex = subTab.ordinal,
            divider = { SolidRule() },
        ) {
            PodcastSubTab.entries.forEach { t ->
                TabMMD(
                    selected = t == subTab,
                    onClick = {
                        editing = false
                        onSubTabChange(t)
                    },
                    text = {
                        TextMMD(
                            stringResource(t.label),
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = if (t == subTab) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 1,
                        )
                    },
                )
            }
        }

        when (subTab) {
            PodcastSubTab.EPISODES -> {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(
                            enabled = !editing,
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = onFilterSort,
                        )
                        .padding(horizontal = Gutter, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextMMD(
                        if (editing) stringResource(R.string.check_listened_edit_delete) else summary,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                DottedDivider(inset = 0.dp)

                if (episodes.isEmpty()) {
                    EmptyNote(
                        if (status != StatusFilter.ALL) stringResource(R.string.no_episodes_filter) else stringResource(R.string.no_podcasts_yet),
                        action = if (status != StatusFilter.ALL) stringResource(R.string.filter_sort) else null,
                        onAction = onFilterSort,
                    )
                    return
                }

                ScrollList(Modifier.weight(1f), episodesState) {
                    itemsIndexed(episodes, key = { _, t -> t.path }) { idx, track ->
                        if (editing) {
                            EditLibraryRow(
                                track = track,
                                onToggleListened = { onToggleListened(track) },
                                onActions = { onTrackActions(track) },
                                onDelete = { onDeleteTrack(track) },
                            )
                        } else {
                            CleanTrackRow(
                                track = track,
                                playing = track.path == currentPath,
                                onClick = { onPlay(episodes, idx) },
                                onLongClick = { onTrackActions(track) },
                            )
                        }
                        DottedDivider()
                    }
                }
            }
            PodcastSubTab.SHOWS -> {
                if (shows.isEmpty()) {
                    EmptyNote(stringResource(R.string.no_shows_yet))
                    return
                }
                GroupList(
                    groups = shows,
                    listState = showsState,
                    modifier = Modifier.weight(1f),
                    onOpen = onOpenShow,
                )
            }
        }
    }
}

/* ---- Tab 3: Audiobooks (Books | Files) ------------------------------------- */

@Composable
private fun AudiobooksTabScreen(
    tracks: List<Track>,
    subTab: AudiobookSubTab,
    onSubTabChange: (AudiobookSubTab) -> Unit,
    status: StatusFilter,
    sort: SortOrder,
    booksState: LazyListState,
    filesState: LazyListState,
    currentPath: String?,
    onSearch: () -> Unit,
    onFilterSort: () -> Unit,
    onPlay: (String, List<Track>, Int) -> Unit,
    onOpenBook: (String) -> Unit,
    onToggleListened: (Track) -> Unit,
    onTrackActions: (Track) -> Unit,
    onDeleteTrack: (Track) -> Unit,
) {
    val books = remember(tracks) { LibraryLogic.groupByBooks(tracks) }
    val files = remember(tracks, status, sort) {
        LibraryLogic.sortTracks(
            LibraryLogic.filterTracks(tracks, CategoryFilter.AUDIOBOOKS, status),
            sort,
        )
    }
    var editing by remember { mutableStateOf(false) }
    if (subTab != AudiobookSubTab.FILES || files.isEmpty()) editing = false
    BackHandler(editing) { editing = false }

    val summary = listOfNotNull(
        if (status != StatusFilter.ALL) stringResource(status.label) else null,
        stringResource(sort.label),
        "${files.size}",
    ).joinToString(" · ")

    Column(Modifier.fillMaxSize()) {
        val audiobooksLabel = stringResource(R.string.audiobooks)
        AppBar(if (editing) stringResource(R.string.edit) else audiobooksLabel, showRule = false) {
            if (editing) {
                IconButton(onClick = { editing = false }) { Icon(Icons.Filled.Check, stringResource(R.string.done)) }
            } else {
                IconButton(onClick = onSearch) { Icon(Icons.Filled.Search, stringResource(R.string.search)) }
                if (subTab == AudiobookSubTab.FILES) {
                    IconButton(onClick = onFilterSort) { Icon(Icons.Filled.Tune, stringResource(R.string.filter_and_sort)) }
                    if (files.isNotEmpty()) {
                        IconButton(onClick = { editing = true }) { Icon(Icons.Filled.Edit, stringResource(R.string.edit)) }
                    }
                }
            }
        }
        PrimaryTabRowMMD(
            selectedTabIndex = subTab.ordinal,
            divider = { SolidRule() },
        ) {
            AudiobookSubTab.entries.forEach { t ->
                TabMMD(
                    selected = t == subTab,
                    onClick = {
                        editing = false
                        onSubTabChange(t)
                    },
                    text = {
                        TextMMD(
                            stringResource(t.label),
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = if (t == subTab) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 1,
                        )
                    },
                )
            }
        }

        when (subTab) {
            AudiobookSubTab.BOOKS -> {
                if (books.isEmpty()) {
                    EmptyNote(stringResource(R.string.no_audiobooks_yet))
                    return
                }
                ScrollList(Modifier.weight(1f), booksState) {
                    items(books, key = { it.title }) { group ->
                        if (group.tracks.size == 1) {
                            val bookTrack = group.tracks[0]
                            CleanTrackRow(
                                track = bookTrack,
                                playing = bookTrack.path == currentPath,
                                onClick = { onPlay(group.title, group.tracks, 0) },
                                onLongClick = { onTrackActions(bookTrack) },
                            )
                        } else {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(RowHeight)
                                    .clickable(
                                        interactionSource = remember { MutableInteractionSource() },
                                        indication = null,
                                        onClick = { onOpenBook(group.title) },
                                    )
                                    .padding(horizontal = Gutter),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    TextMMD(
                                        group.title,
                                        style = MaterialTheme.typography.titleMedium,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    TextMMD(
                                        group.subtitle,
                                        style = MaterialTheme.typography.bodySmall,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        }
                        DottedDivider()
                    }
                }
            }
            AudiobookSubTab.FILES -> {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(
                            enabled = !editing,
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = onFilterSort,
                        )
                        .padding(horizontal = Gutter, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextMMD(
                        if (editing) stringResource(R.string.check_listened_edit_delete) else summary,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                DottedDivider(inset = 0.dp)

                if (files.isEmpty()) {
                    EmptyNote(
                        if (status != StatusFilter.ALL) stringResource(R.string.no_files_filter)
                        else stringResource(R.string.no_audiobooks_yet),
                        action = if (status != StatusFilter.ALL) stringResource(R.string.filter_sort) else null,
                        onAction = onFilterSort,
                    )
                    return
                }

                ScrollList(Modifier.weight(1f), filesState) {
                    itemsIndexed(files, key = { _, t -> t.path }) { idx, track ->
                        if (editing) {
                            EditLibraryRow(
                                track = track,
                                onToggleListened = { onToggleListened(track) },
                                onActions = { onTrackActions(track) },
                                onDelete = { onDeleteTrack(track) },
                            )
                        } else {
                            CleanTrackRow(
                                track = track,
                                playing = track.path == currentPath,
                                onClick = { onPlay(audiobooksLabel, files, idx) },
                                onLongClick = { onTrackActions(track) },
                            )
                        }
                        DottedDivider()
                    }
                }
            }
        }
    }
}

@Composable
private fun GroupList(
    groups: List<BrowseGroup>,
    listState: LazyListState,
    modifier: Modifier = Modifier,
    onOpen: (String) -> Unit,
) {
    ScrollList(modifier, listState) {
        items(groups, key = { it.title }) { group ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(RowHeight)
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = { onOpen(group.title) },
                    )
                    .padding(horizontal = Gutter),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    TextMMD(
                        group.title,
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    TextMMD(
                        group.subtitle,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            DottedDivider()
        }
    }
}

@Composable
private fun CollectionScreen(
    title: String,
    subtitle: String,
    tracks: List<Track>,
    currentPath: String?,
    onBack: () -> Unit,
    onPlay: (Int) -> Unit,
    onSaveAsPlaylist: () -> Unit,
    onToggleListened: (Track) -> Unit,
    onTrackActions: (Track) -> Unit,
    onDeleteTrack: (Track) -> Unit,
) {
    var editing by remember { mutableStateOf(false) }
    if (tracks.isEmpty()) editing = false
    BackHandler(editing) { editing = false }

    Column(Modifier.fillMaxSize()) {
        AppBar(if (editing) stringResource(R.string.edit) else title, onBack = if (editing) null else onBack) {
            if (editing) {
                IconButton(onClick = { editing = false }) { Icon(Icons.Filled.Check, stringResource(R.string.done)) }
            } else {
                if (tracks.isNotEmpty()) {
                    IconButton(onClick = { onPlay(0) }) { Icon(Icons.Filled.PlayArrow, stringResource(R.string.play_all)) }
                    IconButton(onClick = onSaveAsPlaylist) {
                        Icon(Icons.AutoMirrored.Filled.PlaylistAdd, stringResource(R.string.save_as_playlist))
                    }
                    IconButton(onClick = { editing = true }) { Icon(Icons.Filled.Edit, stringResource(R.string.edit)) }
                }
            }
        }
        val hasResumeItems = tracks.any { it.supportsResume }
        TextMMD(
            if (editing) {
                if (hasResumeItems) stringResource(R.string.check_listened_edit_delete) else stringResource(R.string.tap_actions_delete)
            } else subtitle,
            Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall,
            maxLines = 1,
        )
        DottedDivider(inset = 0.dp)

        ScrollList(Modifier.weight(1f)) {
            itemsIndexed(tracks, key = { _, t -> t.path }) { idx, track ->
                if (editing) {
                    EditLibraryRow(
                        track = track,
                        onToggleListened = { onToggleListened(track) },
                        onActions = { onTrackActions(track) },
                        onDelete = { onDeleteTrack(track) },
                    )
                } else {
                    CleanTrackRow(
                        track = track,
                        playing = track.path == currentPath,
                        showGroup = false,
                        onClick = { onPlay(idx) },
                        onLongClick = { onTrackActions(track) },
                    )
                }
                DottedDivider()
            }
        }
    }
}

/* ---- Tab 3: Playlists ------------------------------------------------------ */

@Composable
private fun PlaylistsTabScreen(
    playlists: List<PlaylistModel>,
    tracksByPath: Map<String, Track>,
    listState: LazyListState,
    onCreate: () -> Unit,
    onOpen: (String) -> Unit,
) {
    Column(Modifier.fillMaxSize()) {
        AppBar(stringResource(R.string.playlists)) {
            IconButton(onClick = onCreate) { Icon(Icons.Filled.Add, stringResource(R.string.new_playlist)) }
        }

        if (playlists.isEmpty()) {
            EmptyNote(
                stringResource(R.string.no_playlists_yet),
                action = stringResource(R.string.new_playlist),
                onAction = onCreate,
            )
            return
        }

        ScrollList(Modifier.weight(1f), listState) {
            items(playlists, key = { it.name }) { pl ->
                val count = pl.trackPaths.count { it in tracksByPath }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(RowHeight)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = { onOpen(pl.name) },
                        )
                        .padding(horizontal = Gutter),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextMMD(
                        pl.name,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(12.dp))
                    TextMMD("$count", style = MaterialTheme.typography.bodyMedium)
                }
                DottedDivider()
            }
        }
    }
}

@Composable
private fun PlaylistDetailScreen(
    playlist: PlaylistModel,
    tracks: List<Track>,
    currentPath: String?,
    canWriteFiles: Boolean,
    onBack: () -> Unit,
    onNeedWriteAccess: () -> Unit,
    onPlay: (Int) -> Unit,
    onTrackActions: (Track) -> Unit,
    onAddTracks: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
    onSaveOrder: (List<Track>) -> Unit,
) {
    var editing by remember { mutableStateOf(false) }
    BackHandler(editing) { editing = false }

    Column(Modifier.fillMaxSize()) {
        AppBar(if (editing) stringResource(R.string.edit) else playlist.name, onBack = if (editing) null else onBack) {
            if (editing) {
                IconButton(onClick = {
                    if (canWriteFiles) onAddTracks() else onNeedWriteAccess()
                }) { Icon(Icons.Filled.Add, stringResource(R.string.add_tracks)) }
                IconButton(onClick = {
                    if (canWriteFiles) onRename() else onNeedWriteAccess()
                }) { Icon(Icons.Filled.DriveFileRenameOutline, stringResource(R.string.rename)) }
                IconButton(onClick = {
                    if (canWriteFiles) onDelete() else onNeedWriteAccess()
                }) { Icon(Icons.Filled.Delete, stringResource(R.string.delete_playlist)) }
                IconButton(onClick = { editing = false }) { Icon(Icons.Filled.Check, stringResource(R.string.done)) }
            } else {
                if (tracks.isNotEmpty()) {
                    IconButton(onClick = { onPlay(0) }) { Icon(Icons.Filled.PlayArrow, stringResource(R.string.play)) }
                }
                IconButton(onClick = {
                    if (canWriteFiles) editing = true else onNeedWriteAccess()
                }) { Icon(Icons.Filled.Edit, stringResource(R.string.edit_playlist)) }
            }
        }
        TextMMD(
            if (editing) stringResource(R.string.reorder_tracks) else stringResource(R.string.track_count, tracks.size),
            Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall,
            maxLines = 1,
        )
        DottedDivider(inset = 0.dp)

        if (tracks.isEmpty()) {
            EmptyNote(
                stringResource(R.string.playlist_empty),
                action = stringResource(R.string.add_tracks),
                onAction = { if (canWriteFiles) onAddTracks() else onNeedWriteAccess() },
            )
            return
        }

        ScrollList(Modifier.weight(1f)) {
            itemsIndexed(tracks, key = { idx, t -> "${t.path}#$idx" }) { idx, track ->
                if (editing) {
                    EditPlaylistRow(
                        track = track,
                        canUp = idx > 0,
                        canDown = idx < tracks.lastIndex,
                        onUp = {
                            val next = tracks.toMutableList()
                            val item = next.removeAt(idx)
                            next.add(idx - 1, item)
                            onSaveOrder(next)
                        },
                        onDown = {
                            val next = tracks.toMutableList()
                            val item = next.removeAt(idx)
                            next.add(idx + 1, item)
                            onSaveOrder(next)
                        },
                        onRemove = {
                            val next = tracks.toMutableList().apply { removeAt(idx) }
                            onSaveOrder(next)
                        },
                    )
                } else {
                    CleanTrackRow(
                        track = track,
                        playing = track.path == currentPath,
                        onClick = { onPlay(idx) },
                        onLongClick = { onTrackActions(track) },
                    )
                }
                DottedDivider()
            }
        }
    }
}

/* ---- Fixed-Height Rows (Follow the Lines: exact 72dp in all modes) --------- */

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun CleanTrackRow(
    track: Track,
    playing: Boolean,
    showGroup: Boolean = true,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val context = LocalContext.current
    if (track.supportsResume) {
        val dateText = track.publishedAtSec
            ?.takeUnless { track.publishedYearOnly }
            ?.let { LibraryLogic.formatUploadDate(it, yearOnly = false) }
        val statusText = when {
            track.isListened -> stringResource(R.string.finished)
            track.inProgress && track.durationMs > 0L -> LibraryLogic.formatTimeLeft(track.remainingMs)
            track.durationMs > 0L -> LibraryLogic.formatLengthWords(track.durationMs)
            else -> ""
        }
        val metaLine = listOfNotNull(dateText, statusText.ifEmpty { null }).joinToString(" · ")
        val rowModifier = Modifier
            .fillMaxWidth()
            .height(if (showGroup) 86.dp else RowHeight)
            .combinedClickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onClick,
                onLongClick = {
                    hapticBuzz(context)
                    onLongClick()
                },
            )
            .padding(horizontal = Gutter)

        Column(
            modifier = rowModifier,
            verticalArrangement = Arrangement.Center,
        ) {
            if (showGroup && track.subtitleLabel.isNotBlank()) {
                TextMMD(
                    track.subtitleLabel,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(2.dp))
            }
            TextMMD(
                if (playing) stringResource(R.string.playing_track, track.title) else track.title,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = if (playing) FontWeight.Bold else FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (metaLine.isNotEmpty()) {
                Spacer(Modifier.height(2.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    TextMMD(
                        metaLine,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = if (track.inProgress || playing) FontWeight.Bold else FontWeight.Normal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (track.isListened) {
                        Spacer(Modifier.width(5.dp))
                        Icon(
                            imageVector = Icons.Filled.CheckCircle,
                            contentDescription = stringResource(R.string.finished),
                            modifier = Modifier.size(14.dp),
                            tint = Color.Black,
                        )
                    }
                }
            }
        }
        return
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(RowHeight)
            .combinedClickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onClick,
                onLongClick = {
                    hapticBuzz(context)
                    onLongClick()
                },
            )
            .padding(horizontal = Gutter),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            TextMMD(
                if (playing) stringResource(R.string.playing_track, track.title) else track.title,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = if (playing) FontWeight.Bold else FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            TextMMD(
                track.subtitleLabel,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.width(10.dp))
        if (track.durationMs > 0L) {
            TextMMD(
                LibraryLogic.formatDuration(track.durationMs),
                style = MaterialTheme.typography.labelMedium,
                fontWeight = if (playing) FontWeight.Bold else FontWeight.Medium,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun EditLibraryRow(
    track: Track,
    onToggleListened: () -> Unit,
    onActions: () -> Unit,
    onDelete: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(RowHeight)
            .padding(start = if (track.supportsResume) 8.dp else Gutter, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (track.supportsResume) {
            CheckboxMMD(
                checked = track.isListened,
                onCheckedChange = { onToggleListened() },
            )
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onActions,
                )
                .padding(horizontal = if (track.supportsResume) 6.dp else 0.dp),
        ) {
            TextMMD(
                track.title,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            TextMMD(
                track.subtitleLabel,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        IconButton(onClick = onDelete) { Icon(Icons.Filled.Close, stringResource(R.string.delete_file)) }
    }
}

@Composable
private fun EditPlaylistRow(
    track: Track,
    canUp: Boolean,
    canDown: Boolean,
    onUp: () -> Unit,
    onDown: () -> Unit,
    onRemove: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(RowHeight)
            .padding(start = Gutter, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            TextMMD(
                track.title,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            TextMMD(
                track.subtitleLabel,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (canUp) IconButton(onClick = onUp) { Icon(Icons.Filled.KeyboardArrowUp, stringResource(R.string.move_up)) }
        else Spacer(Modifier.size(48.dp))
        if (canDown) IconButton(onClick = onDown) { Icon(Icons.Filled.KeyboardArrowDown, stringResource(R.string.move_down)) }
        else Spacer(Modifier.size(48.dp))
        IconButton(onClick = onRemove) { Icon(Icons.Filled.Close, stringResource(R.string.remove)) }
    }
}

/* ---- Full-Screen Push Screens (Zero Dim Scrims, Zero Modal Animations) ----- */

@Composable
private fun SearchScreen(
    tracks: List<Track>,
    currentPath: String?,
    onBack: () -> Unit,
    onPlay: (List<Track>, Int) -> Unit,
    onTrackActions: (Track) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    val results = remember(tracks, query) { LibraryLogic.searchTracks(tracks, query) }
    val focusRequester = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) {
        focusRequester.requestFocus()
        keyboard?.show()
    }

    Column(Modifier.fillMaxSize().background(Color.White)) {
        // Search-focused top bar: input replaces title to maximize visible results above the keyboard.
        Row(
            Modifier
                .fillMaxWidth()
                .height(60.dp)
                .padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onBack) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), tint = Color.Black)
            }
            Box(
                Modifier.weight(1f).padding(horizontal = 4.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                if (query.isEmpty()) {
                    TextMMD(stringResource(R.string.search), style = MaterialTheme.typography.titleMedium)
                }
                BasicTextField(
                    value = query,
                    onValueChange = { query = it },
                    singleLine = true,
                    textStyle = MaterialTheme.typography.titleMedium.copy(color = Color.Black),
                    cursorBrush = SolidColor(Color.Black),
                    modifier = Modifier.fillMaxWidth().focusRequester(focusRequester),
                )
            }
            if (query.isNotEmpty()) {
                IconButton(onClick = { query = "" }) {
                    Icon(Icons.Filled.Close, stringResource(R.string.clear), tint = Color.Black)
                }
            }
        }
        SolidRule()
        if (results.isEmpty()) {
            EmptyNote(stringResource(R.string.no_matches))
            return
        }
        ScrollList(Modifier.weight(1f)) {
            itemsIndexed(results, key = { _, t -> t.path }) { idx, track ->
                CleanTrackRow(
                    track = track,
                    playing = track.path == currentPath,
                    onClick = { onPlay(results, idx) },
                    onLongClick = { onTrackActions(track) },
                )
                DottedDivider()
            }
        }
    }
}

@Composable
private fun FilterSortScreen(
    title: String,
    status: StatusFilter?,
    sort: SortOrder,
    sortOptions: List<SortOrder>,
    onStatusChange: (StatusFilter) -> Unit,
    onSortChange: (SortOrder) -> Unit,
    onReset: () -> Unit,
    onBack: () -> Unit,
) {
    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(title, onBack = onBack) {
            IconButton(onClick = onBack) { Icon(Icons.Filled.Check, stringResource(R.string.done)) }
        }
        Column(
            Modifier
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(Gutter),
            verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            if (status != null) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextMMD(stringResource(R.string.status), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        StatusFilter.entries.forEach { s ->
                            ChoiceButton(stringResource(s.label), s == status, Modifier.weight(1f)) { onStatusChange(s) }
                        }
                    }
                }
                DottedDivider(inset = 0.dp)
            }

            Column {
                TextMMD(stringResource(R.string.sort_by), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(6.dp))
                sortOptions.forEach { option ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 52.dp)
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                onClick = { onSortChange(option) },
                            ),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButtonMMD(selected = option == sort, onClick = { onSortChange(option) })
                        Spacer(Modifier.width(12.dp))
                        TextMMD(
                            stringResource(option.label),
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = if (option == sort) FontWeight.Bold else FontWeight.Medium,
                        )
                    }
                }
            }
        }
        SolidRule()
        Row(
            Modifier.fillMaxWidth().padding(Gutter),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            SecondaryButton(stringResource(R.string.reset), Modifier.weight(1f), onClick = onReset)
            PrimaryButton(stringResource(R.string.done), Modifier.weight(1f), onClick = onBack)
        }
    }
}

@Composable
private fun TrackActionsScreen(
    track: Track,
    onBack: () -> Unit,
    onPlayNext: (() -> Unit)? = null,
    onAddToQueue: (() -> Unit)? = null,
    onRemoveFromQueue: (() -> Unit)? = null,
    onSaveToPlaylist: () -> Unit,
    onToggleListened: () -> Unit,
    onDelete: () -> Unit,
) {
    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(stringResource(R.string.track), onBack = onBack)
        Column(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = Gutter, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            TextMMD(
                track.title,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            TextMMD(
                "${track.subtitleLabel} · ${LibraryLogic.formatDuration(track.durationMs)}",
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        DottedDivider(inset = 0.dp)
        Column(Modifier.weight(1f)) {
            if (onRemoveFromQueue != null) {
                ActionRow(Icons.Filled.PlaylistRemove, stringResource(R.string.remove_from_queue), onClick = onRemoveFromQueue)
                DottedDivider()
            } else {
                if (onPlayNext != null) {
                    ActionRow(Icons.AutoMirrored.Filled.PlaylistPlay, stringResource(R.string.play_next_queue), onClick = onPlayNext)
                    DottedDivider()
                }
                if (onAddToQueue != null) {
                    ActionRow(Icons.AutoMirrored.Filled.QueueMusic, stringResource(R.string.play_last_queue), onClick = onAddToQueue)
                    DottedDivider()
                }
            }
            ActionRow(Icons.AutoMirrored.Filled.PlaylistAdd, stringResource(R.string.save_to_playlist), onClick = onSaveToPlaylist)
            DottedDivider()
            if (track.supportsResume) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(64.dp)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = onToggleListened,
                        )
                        .padding(horizontal = Gutter),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        imageVector = if (track.isListened) Icons.Filled.CheckCircle else Icons.Filled.RadioButtonUnchecked,
                        contentDescription = null,
                        modifier = Modifier.size(24.dp),
                        tint = Color.Black,
                    )
                    Spacer(Modifier.width(16.dp))
                    TextMMD(stringResource(R.string.listened), style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                    SwitchMMD(checked = track.isListened, onCheckedChange = { onToggleListened() })
                }
                DottedDivider()
            }
            ActionRow(Icons.Filled.Delete, stringResource(R.string.delete), onClick = onDelete)
            DottedDivider()
        }
    }
}

@Composable
private fun ActionRow(icon: ImageVector, label: String, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(64.dp)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onClick,
            )
            .padding(horizontal = Gutter),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, modifier = Modifier.size(24.dp), tint = Color.Black)
        Spacer(Modifier.width(16.dp))
        TextMMD(label, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun PickPlaylistScreen(
    subtitle: String,
    targetPaths: Set<String>,
    playlists: List<PlaylistModel>,
    onBack: () -> Unit,
    onPick: (PlaylistModel) -> Unit,
    onCreateAndAdd: (String) -> Unit,
) {
    var newName by remember { mutableStateOf("") }

    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(if (targetPaths.size > 1) stringResource(R.string.save_queue) else stringResource(R.string.add_to_playlist), onBack = onBack)
        TextMMD(
            subtitle,
            Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 10.dp),
            style = MaterialTheme.typography.bodySmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        DottedDivider(inset = 0.dp)
        ScrollList(Modifier.weight(1f)) {
            items(playlists, key = { it.name }) { pl ->
                val alreadyIn = targetPaths.isNotEmpty() && targetPaths.all { it in pl.trackPaths }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(RowHeight)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = { onPick(pl) },
                        )
                        .padding(horizontal = Gutter),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    TextMMD(
                        pl.name,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (alreadyIn) TextMMD("✓", style = MaterialTheme.typography.titleMedium)
                }
                DottedDivider()
            }
        }
        SolidRule()
        Row(
            Modifier.fillMaxWidth().padding(Gutter),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextFieldMMD(
                value = newName,
                onValueChange = { newName = it },
                placeholder = { TextMMD(stringResource(R.string.new_playlist)) },
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
            SecondaryButton(
                stringResource(R.string.add),
                enabled = newName.isNotBlank(),
                onClick = { onCreateAndAdd(newName.trim()) },
            )
        }
    }
}

@Composable
private fun AddTracksScreen(
    playlist: PlaylistModel,
    allTracks: List<Track>,
    onBack: () -> Unit,
    onConfirm: (List<Track>) -> Unit,
) {
    val existing = remember(playlist) { playlist.trackPaths.toSet() }
    val candidates = remember(allTracks, existing) {
        LibraryLogic.sortTracks(allTracks.filter { it.path !in existing }, SortOrder.RECENTLY_ADDED)
    }
    var selected by remember { mutableStateOf<Set<String>>(emptySet()) }

    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(stringResource(R.string.add_to_playlist_title, playlist.name), onBack = onBack) {
            if (selected.isNotEmpty()) {
                IconButton(onClick = {
                    onConfirm(candidates.filter { it.path in selected })
                }) { Icon(Icons.Filled.Check, stringResource(R.string.add)) }
            }
        }
        if (candidates.isEmpty()) {
            EmptyNote(stringResource(R.string.all_tracks_already))
            return
        }
        ScrollList(Modifier.weight(1f)) {
            items(candidates, key = { it.path }) { track ->
                val checked = track.path in selected
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(RowHeight)
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = {
                                selected = if (checked) selected - track.path else selected + track.path
                            },
                        )
                        .padding(start = 8.dp, end = Gutter),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CheckboxMMD(
                        checked = checked,
                        onCheckedChange = {
                            selected = if (it) selected + track.path else selected - track.path
                        },
                    )
                    Spacer(Modifier.width(8.dp))
                    Column(Modifier.weight(1f)) {
                        TextMMD(track.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        TextMMD(track.subtitleLabel, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                DottedDivider()
            }
        }
        SolidRule()
        PrimaryButton(
            if (selected.isEmpty()) stringResource(R.string.select_tracks) else stringResource(R.string.add_count, selected.size),
            Modifier.fillMaxWidth().padding(Gutter),
            enabled = selected.isNotEmpty(),
        ) { onConfirm(candidates.filter { it.path in selected }) }
    }
}

@Composable
private fun TextEntryScreen(
    title: String,
    initial: String,
    actionLabel: String,
    onBack: () -> Unit,
    onSubmit: (String) -> Unit,
) {
    var value by remember { mutableStateOf(initial) }
    val focusRequester = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Unit) {
        focusRequester.requestFocus()
        keyboard?.show()
    }
    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(title, onBack = onBack)
        Column(
            Modifier.weight(1f).fillMaxWidth().padding(Gutter),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            TextFieldMMD(
                value = value,
                onValueChange = { value = it },
                placeholder = { TextMMD(stringResource(R.string.name)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().focusRequester(focusRequester),
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                SecondaryButton(stringResource(R.string.cancel), Modifier.weight(1f), onClick = onBack)
                PrimaryButton(actionLabel, Modifier.weight(1f), enabled = value.isNotBlank()) {
                    onSubmit(value.trim())
                }
            }
        }
    }
}

@Composable
private fun ConfirmScreen(
    title: String,
    message: String,
    actionLabel: String,
    onBack: () -> Unit,
    onConfirm: () -> Unit,
) {
    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(title, onBack = onBack)
        Column(
            Modifier.weight(1f).fillMaxWidth().padding(24.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            TextMMD(message, style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(28.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                SecondaryButton(stringResource(R.string.cancel), Modifier.weight(1f), onClick = onBack)
                PrimaryButton(actionLabel, Modifier.weight(1f), onClick = onConfirm)
            }
        }
    }
}
