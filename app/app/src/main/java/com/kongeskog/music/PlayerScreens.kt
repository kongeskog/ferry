package com.kongeskog.music

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.PlaylistAdd
import androidx.compose.material.icons.automirrored.filled.QueueMusic
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.DeleteSweep
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Forward10
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.RadioButtonUnchecked
import androidx.compose.material.icons.filled.Repeat
import androidx.compose.material.icons.filled.RepeatOne
import androidx.compose.material.icons.filled.Replay10
import androidx.compose.material.icons.filled.Shuffle
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mudita.mmd.components.slider.SliderMMD
import com.mudita.mmd.components.text.TextMMD
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun MiniPlayerBar(
    track: Track,
    isPlaying: Boolean,
    positionMs: Long,
    durationMs: Long,
    queueCount: Int,
    onOpen: () -> Unit,
    onOpenQueue: () -> Unit,
    onTogglePlay: () -> Unit,
) {
    val resumed = LocalResumed.current
    var tick by remember { mutableIntStateOf(0) }
    LaunchedEffect(resumed, isPlaying, track.path) {
        if (!resumed || !isPlaying) return@LaunchedEffect
        while (true) {
            delay(2000L)
            tick++
        }
    }
    val livePos = remember(positionMs, tick, resumed, track.path) {
        if (isPlaying) PlaybackController.currentPositionMs() else positionMs
    }
    val duration = durationMs.coerceAtLeast(track.durationMs)
    val progress = if (duration > 0L) (livePos.toFloat() / duration.toFloat()).coerceIn(0f, 1f) else 0f

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(64.dp)
            .background(Color.White)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onOpen,
            ),
    ) {
        Row(
            modifier = Modifier
                .fillMaxSize()
                .padding(start = Gutter, end = 4.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                TextMMD(
                    track.title,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                TextMMD(
                    track.subtitleLabel,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            IconButton(onClick = onOpenQueue) {
                Box(contentAlignment = Alignment.Center) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Filled.QueueMusic,
                        contentDescription = if (queueCount > 0) stringResource(R.string.queue_with_count, queueCount) else stringResource(R.string.queue),
                        modifier = Modifier.size(26.dp),
                        tint = Color.Black,
                    )
                }
            }
            IconButton(onClick = onTogglePlay) {
                Icon(
                    imageVector = if (isPlaying) Icons.Filled.Pause else Icons.Filled.PlayArrow,
                    contentDescription = if (isPlaying) stringResource(R.string.pause) else stringResource(R.string.play),
                    modifier = Modifier.size(32.dp),
                    tint = Color.Black,
                )
            }
        }
        // Thick solid black progress bar flush along the bottom edge above the 2px SolidRule.
        if (progress > 0f) {
            Box(
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .fillMaxWidth(progress)
                    .height(4.dp)
                    .background(Color.Black),
            )
        }
    }
}

@Composable
fun NowPlayingScreen(
    playback: PlaybackState,
    onBack: () -> Unit,
    onOpenQueue: () -> Unit,
    onToggleListened: (Track) -> Unit,
    onAddToPlaylist: (Track) -> Unit,
    onDelete: (Track) -> Unit,
) {
    val track = playback.currentTrack ?: return
    val resumed = LocalResumed.current
    var tick by remember { mutableIntStateOf(0) }
    // Only tick while visible in the foreground and actively playing.
    LaunchedEffect(resumed, playback.isPlaying, track.path) {
        if (!resumed || !playback.isPlaying) return@LaunchedEffect
        while (true) {
            delay(1000L)
            tick++
        }
    }
    val livePos = remember(playback.positionMs, tick, resumed) {
        if (playback.isPlaying) PlaybackController.currentPositionMs() else playback.positionMs
    }
    val duration = playback.durationMs.coerceAtLeast(track.durationMs).coerceAtLeast(1L)
    val speedLabel = when (playback.speed) {
        1.0f -> "1x"
        1.25f -> "1.25x"
        1.5f -> "1.5x"
        1.75f -> "1.75x"
        2.0f -> "2x"
        else -> "${playback.speed}x"
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.White),
    ) {
        AppBar(
            title = when {
                track.isPodcast -> track.showName
                track.isAudiobook -> track.bookTitle
                else -> stringResource(R.string.now_playing)
            },
            onBack = onBack,
            actions = {
                IconButton(onClick = { onDelete(track) }) {
                    Icon(Icons.Filled.Delete, stringResource(R.string.delete), tint = Color.Black)
                }
                IconButton(onClick = onOpenQueue) {
                    Icon(Icons.AutoMirrored.Filled.QueueMusic, stringResource(R.string.queue), tint = Color.Black)
                }
            },
        )

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(horizontal = 24.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.SpaceBetween,
        ) {
            // Track identity
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TextMMD(
                    track.title,
                    fontSize = 26.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                TextMMD(
                    if (track.isPodcast) track.showName else track.displayArtist,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (track.isMusic && track.album.isNotBlank()) {
                    TextMMD(
                        track.album,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                } else if (track.supportsResume && track.publishedAtSec != null && !track.publishedYearOnly) {
                    TextMMD(
                        LibraryLogic.formatUploadDate(track.publishedAtSec, yearOnly = false),
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                    )
                }
            }

            // Scrubber + fixed-width timer digits
            Column {
                SliderMMD(
                    value = livePos.coerceIn(0L, duration).toFloat(),
                    onValueChange = { PlaybackController.seekTo(it.toLong()) },
                    valueRange = 0f..duration.toFloat(),
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(4.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    FixedDigits(LibraryLogic.formatDuration(livePos), 15.sp)
                    FixedDigits(LibraryLogic.formatDuration(duration), 15.sp)
                }

                Spacer(Modifier.height(28.dp))

                // Main transport: optically even spacing across Prev, -10s, Play/Pause, +10s, Next
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = { PlaybackController.previous() }, modifier = Modifier.size(48.dp)) {
                        Icon(Icons.Filled.SkipPrevious, stringResource(R.string.previous), Modifier.size(34.dp), tint = Color.Black)
                    }
                    Spacer(Modifier.width(4.dp))
                    HoldSeekButton(
                        icon = Icons.Filled.Replay10,
                        contentDescription = stringResource(R.string.rewind_10),
                        tapDeltaMs = -10_000L,
                        holdStepMs = -5_000L,
                    )
                    Spacer(Modifier.width(16.dp))
                    Box(
                        modifier = Modifier
                            .size(68.dp)
                            .background(Color.Black, CircleShape)
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                onClick = { PlaybackController.togglePlayPause() },
                            ),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = if (playback.isPlaying) Icons.Filled.Pause else Icons.Filled.PlayArrow,
                            contentDescription = if (playback.isPlaying) stringResource(R.string.pause) else stringResource(R.string.play),
                            modifier = Modifier.size(38.dp),
                            tint = Color.White,
                        )
                    }
                    Spacer(Modifier.width(16.dp))
                    HoldSeekButton(
                        icon = Icons.Filled.Forward10,
                        contentDescription = stringResource(R.string.forward_10),
                        tapDeltaMs = 10_000L,
                        holdStepMs = 5_000L,
                    )
                    Spacer(Modifier.width(4.dp))
                    IconButton(onClick = { PlaybackController.next() }, modifier = Modifier.size(48.dp)) {
                        Icon(Icons.Filled.SkipNext, stringResource(R.string.next), Modifier.size(34.dp), tint = Color.Black)
                    }
                }

                Spacer(Modifier.height(28.dp))

                // Uniform 56x48dp secondary tiles — zero layout shift when cycling speed or toggling states.
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconToggleButton(
                        icon = if (playback.repeatMode == RepeatMode.ONE) Icons.Filled.RepeatOne else Icons.Filled.Repeat,
                        contentDescription = stringResource(R.string.repeat),
                        active = playback.repeatMode != RepeatMode.OFF,
                        onClick = { PlaybackController.cycleRepeatMode() },
                    )
                    IconToggleButton(
                        icon = Icons.Filled.Shuffle,
                        contentDescription = stringResource(R.string.shuffle),
                        active = playback.shuffle,
                        onClick = { PlaybackController.toggleShuffle() },
                    )
                    Box(
                        modifier = Modifier
                            .width(ActionTileWidth)
                            .height(ActionTileHeight)
                            .background(if (playback.speed != 1.0f) Color.Black else Color.White, RoundedCornerShape(8.dp))
                            .border(BorderStroke(1.5.dp, Color.Black), RoundedCornerShape(8.dp))
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                onClick = { PlaybackController.cycleSpeed() },
                            ),
                        contentAlignment = Alignment.Center,
                    ) {
                        TextMMD(
                            text = speedLabel,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Bold,
                            color = if (playback.speed != 1.0f) Color.White else Color.Black,
                            maxLines = 1,
                            softWrap = false,
                        )
                    }
                    if (track.supportsResume) {
                        IconToggleButton(
                            icon = if (track.isListened) Icons.Filled.CheckCircle else Icons.Filled.RadioButtonUnchecked,
                            contentDescription = if (track.isListened) stringResource(R.string.listened) else stringResource(R.string.mark_listened),
                            active = track.isListened,
                            onClick = { onToggleListened(track) },
                        )
                    }
                    IconToggleButton(
                        icon = Icons.AutoMirrored.Filled.PlaylistAdd,
                        contentDescription = stringResource(R.string.save_to_playlist),
                        active = false,
                        onClick = { onAddToPlaylist(track) },
                    )
                }
            }
        }
    }
}

/** Tap to jump ±10s; press and hold to continuously rewind / fast-forward until release. */
@Composable
private fun HoldSeekButton(
    icon: ImageVector,
    contentDescription: String,
    tapDeltaMs: Long,
    holdStepMs: Long,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    Box(
        modifier = Modifier
            .size(48.dp)
            .pointerInput(tapDeltaMs, holdStepMs) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    var held = false
                    val job = scope.launch {
                        delay(350L)
                        held = true
                        hapticBuzz(context, 65L)
                        while (true) {
                            PlaybackController.seekBy(holdStepMs)
                            delay(250L)
                        }
                    }
                    waitForUpOrCancellation()
                    job.cancel()
                    if (!held) {
                        PlaybackController.seekBy(tapDeltaMs)
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription, Modifier.size(36.dp), tint = Color.Black)
    }
}

@Composable
fun QueueScreen(
    playback: PlaybackState,
    onBack: () -> Unit,
    onSelectQueue: (Int) -> Unit,
    onSelectUpcoming: (Int) -> Unit,
    onQueueTrackActions: (Int, Track) -> Unit,
    onUpcomingTrackActions: (Track) -> Unit,
    onSaveQueue: () -> Unit,
    onRequestClearQueue: () -> Unit,
) {
    val userQueue = playback.userQueue
    val userQueueIndex = playback.userQueueIndex
    val upcoming = playback.upcomingContext
    var editing by remember { mutableStateOf(false) }
    if (userQueue.isEmpty()) editing = false
    BackHandler(editing) { editing = false }
    val listState = rememberLazyListState(
        initialFirstVisibleItemIndex = if (userQueueIndex < 4) 0 else userQueueIndex.coerceAtMost(userQueue.size),
    )

    Column(Modifier.fillMaxSize().background(Color.White)) {
        AppBar(if (editing) stringResource(R.string.edit_queue) else stringResource(R.string.queue), onBack = if (editing) null else onBack) {
            if (editing) {
                IconButton(
                    onClick = {
                        if (userQueue.size > 1) onRequestClearQueue()
                        else PlaybackController.clearUserQueue()
                    },
                ) {
                    Icon(Icons.Filled.DeleteSweep, stringResource(R.string.clear_queue), tint = Color.Black)
                }
                IconButton(onClick = { editing = false }) {
                    Icon(Icons.Filled.Check, stringResource(R.string.done), tint = Color.Black)
                }
            } else if (userQueue.isNotEmpty()) {
                IconButton(onClick = onSaveQueue) {
                    Icon(Icons.AutoMirrored.Filled.PlaylistAdd, stringResource(R.string.save_queue), tint = Color.Black)
                }
                IconButton(onClick = { editing = true }) {
                    Icon(Icons.Filled.Edit, stringResource(R.string.edit_queue), tint = Color.Black)
                }
            }
        }

        if (userQueue.isEmpty() && upcoming.isEmpty()) {
            EmptyNote(stringResource(R.string.nothing_playing))
            return
        }

        val queueHeaderTitle = if (userQueueIndex in userQueue.indices) {
            stringResource(R.string.queue_position, userQueueIndex + 1, userQueue.size)
        } else {
            stringResource(R.string.queue_count, userQueue.size)
        }
        val nextFromTitle = stringResource(
            R.string.next_from,
            playback.contextName.ifBlank { stringResource(R.string.list) },
        )
        ScrollList(Modifier.weight(1f), listState) {
            if (userQueue.isNotEmpty()) {
                item(key = "hdr-queue") {
                    QueueHeaderBar(
                        title = queueHeaderTitle,
                        showControls = !editing,
                        repeatMode = playback.repeatMode,
                        shuffle = playback.shuffle,
                        onCycleRepeat = { PlaybackController.cycleRepeatMode() },
                        onToggleShuffle = { PlaybackController.toggleShuffle() },
                    )
                }
                itemsIndexed(userQueue, key = { idx, t -> "uq-${t.path}#$idx" }) { idx, track ->
                    val isCurrent = idx == userQueueIndex
                    if (editing) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(RowHeight)
                                .padding(end = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(
                                modifier = Modifier
                                    .width(4.dp)
                                    .fillMaxHeight()
                                    .background(if (isCurrent) Color.Black else Color.Transparent),
                            )
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                TextMMD(
                                    if (isCurrent) stringResource(R.string.playing_track, track.title) else track.title,
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = if (isCurrent) FontWeight.Bold else FontWeight.Medium,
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
                            if (idx > 0) {
                                IconButton(onClick = { PlaybackController.moveUserQueueItem(idx, idx - 1) }) {
                                    Icon(Icons.Filled.KeyboardArrowUp, stringResource(R.string.move_up), tint = Color.Black)
                                }
                            } else {
                                Spacer(Modifier.size(48.dp))
                            }
                            if (idx < userQueue.lastIndex) {
                                IconButton(onClick = { PlaybackController.moveUserQueueItem(idx, idx + 1) }) {
                                    Icon(Icons.Filled.KeyboardArrowDown, stringResource(R.string.move_down), tint = Color.Black)
                                }
                            } else {
                                Spacer(Modifier.size(48.dp))
                            }
                            IconButton(onClick = { PlaybackController.removeUserQueueItem(idx) }) {
                                Icon(Icons.Filled.Close, stringResource(R.string.remove), tint = Color.Black)
                            }
                        }
                    } else {
                        QueueTrackRow(
                            track = track,
                            active = isCurrent,
                            onClick = { onSelectQueue(idx) },
                            onLongClick = { onQueueTrackActions(idx, track) },
                        )
                    }
                    DottedDivider()
                }
            }

            if (upcoming.isNotEmpty()) {
                item(key = "hdr-ctx") { QueueSectionHeader(nextFromTitle) }
                itemsIndexed(upcoming, key = { idx, t -> "ctx-${t.path}#$idx" }) { offset, track ->
                    QueueTrackRow(
                        track = track,
                        active = false,
                        onClick = { onSelectUpcoming(offset) },
                        onLongClick = { onUpcomingTrackActions(track) },
                    )
                    DottedDivider()
                }
            }
        }
    }
}

@Composable
private fun QueueHeaderBar(
    title: String,
    showControls: Boolean,
    repeatMode: RepeatMode,
    shuffle: Boolean,
    onCycleRepeat: () -> Unit,
    onToggleShuffle: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().background(Color.White)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(48.dp)
                .padding(start = Gutter, end = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextMMD(
                title,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (showControls) {
                QueueMiniToggle(
                    icon = if (repeatMode == RepeatMode.ONE) Icons.Filled.RepeatOne else Icons.Filled.Repeat,
                    contentDescription = when (repeatMode) {
                        RepeatMode.OFF -> stringResource(R.string.repeat_off)
                        RepeatMode.ALL -> stringResource(R.string.repeat_all)
                        RepeatMode.ONE -> stringResource(R.string.repeat_one)
                    },
                    active = repeatMode != RepeatMode.OFF,
                    onClick = onCycleRepeat,
                )
                QueueMiniToggle(
                    icon = Icons.Filled.Shuffle,
                    contentDescription = if (shuffle) stringResource(R.string.shuffle_on) else stringResource(R.string.shuffle_off),
                    active = shuffle,
                    onClick = onToggleShuffle,
                )
            }
        }
        DottedDivider(inset = 0.dp)
    }
}

@Composable
private fun QueueMiniToggle(
    icon: ImageVector,
    contentDescription: String,
    active: Boolean,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .size(48.dp)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onClick,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .width(38.dp)
                .height(32.dp)
                .background(if (active) Color.Black else Color.White, RoundedCornerShape(8.dp))
                .border(BorderStroke(1.5.dp, Color.Black), RoundedCornerShape(8.dp)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = contentDescription,
                tint = if (active) Color.White else Color.Black,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
private fun QueueSectionHeader(title: String) {
    Column(Modifier.fillMaxWidth().background(Color.White)) {
        TextMMD(
            title,
            modifier = Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 10.dp),
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.Bold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        DottedDivider(inset = 0.dp)
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun QueueTrackRow(
    track: Track,
    active: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val context = LocalContext.current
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
            .padding(end = Gutter),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .width(4.dp)
                .fillMaxHeight()
                .background(if (active) Color.Black else Color.Transparent),
        )
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            TextMMD(
                if (active) stringResource(R.string.playing_track, track.title) else track.title,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val sub = buildList {
                if (track.supportsResume && !track.publishedYearOnly) {
                    track.publishedAtSec?.let { add(LibraryLogic.formatUploadDate(it, yearOnly = false)) }
                }
                if (track.subtitleLabel.isNotBlank()) add(track.subtitleLabel)
                if (track.inProgress && track.durationMs > 0L) {
                    add(LibraryLogic.formatTimeLeft(track.remainingMs))
                }
            }.joinToString(" · ")
            TextMMD(
                sub,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.width(10.dp))
        if (!track.inProgress && track.durationMs > 0L) {
            TextMMD(
                LibraryLogic.formatDuration(track.durationMs),
                style = MaterialTheme.typography.labelMedium,
                fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                maxLines = 1,
            )
        }
        Box(Modifier.width(20.dp), contentAlignment = Alignment.CenterEnd) {
            if (track.supportsResume && track.isListened) {
                TextMMD("✓", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
            }
        }
    }
}
