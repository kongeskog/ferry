@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.kongeskog.music

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mudita.mmd.components.text.TextMMD
import com.mudita.mmd.components.text_field.TextFieldMMD
import kotlinx.coroutines.launch

private enum class RadioMode { HOME, SEARCH, ADDRESS }

/** Internet radio: kept stations, directory search and adding a stream by address. */
@Composable
fun RadioTabScreen(
    keptStations: List<RadioStation>,
    onPlayStation: (RadioStation) -> Unit,
    onPlayChannel: (RadioChannel) -> Unit,
    onKeepChannel: (RadioChannel) -> Unit,
    onForgetStation: (RadioStation) -> Unit,
    onKeepAddressStation: (String, String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var mode by remember { mutableStateOf(RadioMode.HOME) }
    var query by remember { mutableStateOf("") }
    var searching by remember { mutableStateOf(false) }
    var searchedFor by remember { mutableStateOf("") }
    var results by remember { mutableStateOf(RadioSearchResults(emptyList(), emptyList())) }
    var openPlace by remember { mutableStateOf<RadioPlace?>(null) }
    var placeChannels by remember { mutableStateOf<List<RadioChannel>>(emptyList()) }
    var loadingPlace by remember { mutableStateOf(false) }
    var addressName by remember { mutableStateOf("") }
    var addressUrl by remember { mutableStateOf("") }
    var addressBusy by remember { mutableStateOf(false) }
    var addressNote by remember { mutableStateOf<String?>(null) }

    BackHandler(enabled = mode != RadioMode.HOME || openPlace != null) {
        when {
            openPlace != null -> openPlace = null
            mode != RadioMode.HOME -> mode = RadioMode.HOME
        }
    }

    val keptIds = keptStations.map { it.id }.toSet()
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(mode) {
        if (mode == RadioMode.SEARCH) runCatching { focusRequester.requestFocus() }
    }

    fun doSearch() {
        val asked = query.trim()
        if (asked.length < 2 || searching) return
        searching = true
        searchedFor = asked
        scope.launch {
            results = RadioBrowser.searchWithFallback(asked, RadioGarden::search, RadioBrowser::search)
            searching = false
        }
    }

    @Composable
    fun ChannelRow(channel: RadioChannel) {
        val kept = keptStations.firstOrNull { it.id == channel.id }
        val sub = listOf(channel.place, channel.country).filter { it.isNotBlank() }.joinToString(" · ")
        Row(
            modifier = Modifier.fillMaxWidth().height(RowHeight).padding(horizontal = Gutter),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                TextMMD(channel.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (sub.isNotBlank()) {
                    TextMMD(sub, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            IconButton(onClick = { onPlayChannel(channel) }) {
                Icon(Icons.Filled.PlayArrow, stringResource(R.string.play), tint = Color.Black)
            }
            IconButton(onClick = {
                if (kept != null) onForgetStation(kept) else onKeepChannel(channel)
            }) {
                Icon(
                    if (kept != null) Icons.Filled.CheckCircle else Icons.Filled.Add,
                    stringResource(if (kept != null) R.string.radio_forget else R.string.radio_keep),
                    tint = Color.Black,
                )
            }
        }
        DottedDivider()
    }

    Column(Modifier.fillMaxSize().background(Color.White)) {
        when (mode) {
            RadioMode.HOME -> {
                AppBar(stringResource(R.string.radio_title)) {
                    IconButton(onClick = { mode = RadioMode.SEARCH }) {
                        Icon(Icons.Filled.Search, stringResource(R.string.search), tint = Color.Black)
                    }
                    IconButton(onClick = {
                        addressName = ""
                        addressUrl = ""
                        addressNote = null
                        mode = RadioMode.ADDRESS
                    }) {
                        Icon(Icons.Filled.Add, stringResource(R.string.radio_add_address), tint = Color.Black)
                    }
                }
                if (keptStations.isEmpty()) {
                    EmptyNote(
                        stringResource(R.string.radio_no_stations),
                        action = stringResource(R.string.radio_search),
                        onAction = { mode = RadioMode.SEARCH },
                    )
                } else {
                    ScrollList(Modifier.weight(1f)) {
                        items(keptStations.size, key = { keptStations[it].id }) { index ->
                            val station = keptStations[index]
                            Row(
                                modifier = Modifier.fillMaxWidth().height(RowHeight).padding(horizontal = Gutter),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    TextMMD(station.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    val sub = listOf(station.place, station.country).filter { it.isNotBlank() }.joinToString(" · ")
                                    if (sub.isNotBlank()) {
                                        TextMMD(sub, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    }
                                }
                                IconButton(onClick = { onPlayStation(station) }) {
                                    Icon(Icons.Filled.PlayArrow, stringResource(R.string.play), tint = Color.Black)
                                }
                                IconButton(onClick = { onForgetStation(station) }) {
                                    Icon(Icons.Filled.Delete, stringResource(R.string.delete), tint = Color.Black)
                                }
                            }
                            DottedDivider()
                        }
                    }
                }
            }
            RadioMode.SEARCH -> {
                AppBar(stringResource(R.string.radio_search), onBack = { mode = RadioMode.HOME })
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    TextFieldMMD(
                        value = query,
                        onValueChange = { query = it },
                        placeholder = { TextMMD(stringResource(R.string.radio_search_hint)) },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Text, imeAction = ImeAction.Search),
                        keyboardActions = KeyboardActions(onSearch = { doSearch() }),
                        modifier = Modifier.weight(1f).focusRequester(focusRequester),
                    )
                    SecondaryButton(stringResource(R.string.radio_search), enabled = query.trim().length >= 2 && !searching) {
                        doSearch()
                    }
                }
                DottedDivider(inset = 0.dp)
                if (openPlace != null) {
                    val place = openPlace!!
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        TextMMD("${place.title} · ${place.country}", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f))
                        SecondaryButton(stringResource(R.string.radio_places), onClick = { openPlace = null })
                    }
                    DottedDivider(inset = 0.dp)
                    if (loadingPlace) {
                        EmptyNote(stringResource(R.string.radio_searching))
                    } else if (placeChannels.isEmpty()) {
                        EmptyNote(stringResource(R.string.radio_no_stations))
                    } else {
                        ScrollList(Modifier.weight(1f)) {
                            items(placeChannels.size, key = { placeChannels[it].id }) { i -> ChannelRow(placeChannels[i]) }
                        }
                    }
                } else {
                    when {
                        searching -> EmptyNote(stringResource(R.string.radio_searching))
                        searchedFor.isNotEmpty() && results.places.isEmpty() && results.channels.isEmpty() ->
                            EmptyNote(stringResource(R.string.radio_no_matches))
                        else -> ScrollList(Modifier.weight(1f)) {
                            if (results.places.isNotEmpty()) {
                                item(key = "places-hdr") {
                                    TextMMD(
                                        stringResource(R.string.radio_places),
                                        Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
                                        style = MaterialTheme.typography.labelMedium,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                                items(results.places.size, key = { "place-${results.places[it].id}" }) { i ->
                                    val place = results.places[i]
                                    Row(
                                        modifier = Modifier.fillMaxWidth().height(RowHeight)
                                            .clickable {
                                                openPlace = place
                                                loadingPlace = true
                                                scope.launch {
                                                    placeChannels = RadioGarden.channelsIn(place)
                                                    loadingPlace = false
                                                }
                                            }
                                            .padding(horizontal = Gutter),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Column(Modifier.weight(1f)) {
                                            TextMMD(place.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                            TextMMD("${place.country} · ${place.stationCount}", style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        }
                                    }
                                    DottedDivider()
                                }
                            }
                            if (results.channels.isNotEmpty()) {
                                item(key = "channels-hdr") {
                                    TextMMD(
                                        stringResource(R.string.radio_stations),
                                        Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
                                        style = MaterialTheme.typography.labelMedium,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                                items(results.channels.size, key = { "ch-${results.channels[it].id}" }) { i ->
                                    ChannelRow(results.channels[i])
                                }
                            }
                        }
                    }
                }
            }
            RadioMode.ADDRESS -> {
                AppBar(stringResource(R.string.radio_add_address), onBack = { mode = RadioMode.HOME })
                Column(
                    Modifier.weight(1f).fillMaxWidth().padding(Gutter),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    TextFieldMMD(
                        value = addressName,
                        onValueChange = { addressName = it },
                        placeholder = { TextMMD(stringResource(R.string.radio_name)) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    TextFieldMMD(
                        value = addressUrl,
                        onValueChange = { addressUrl = it },
                        placeholder = { TextMMD(stringResource(R.string.radio_stream_address)) },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = {
                            if (!addressBusy && addressUrl.isNotBlank()) {
                                addressBusy = true
                                scope.launch {
                                    val outcome = RadioAddress.check(context, addressUrl)
                                    addressBusy = false
                                    when (outcome) {
                                        is RadioAddress.Outcome.Plays -> {
                                            onKeepAddressStation(addressName, outcome.streamUrl)
                                            mode = RadioMode.HOME
                                        }
                                        RadioAddress.Outcome.NotAnAddress -> addressNote = Strings.get(R.string.radio_not_an_address, "That is not a web address.")
                                        RadioAddress.Outcome.Unreachable -> addressNote = Strings.get(R.string.radio_unreachable, "Nothing answered at that address.")
                                        RadioAddress.Outcome.EmptyPlaylist -> addressNote = Strings.get(R.string.radio_empty_playlist, "That playlist names no stream.")
                                        RadioAddress.Outcome.DoesNotPlay -> addressNote = Strings.get(R.string.radio_does_not_play, "Something answered, but it does not play. It was not kept.")
                                    }
                                }
                            }
                        }),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    PrimaryButton(
                        stringResource(R.string.radio_check_keep),
                        Modifier.fillMaxWidth(),
                        enabled = addressName.isNotBlank() && addressUrl.isNotBlank() && !addressBusy,
                    ) {
                        addressBusy = true
                        scope.launch {
                            val outcome = RadioAddress.check(context, addressUrl)
                            addressBusy = false
                            when (outcome) {
                                is RadioAddress.Outcome.Plays -> {
                                    onKeepAddressStation(addressName, outcome.streamUrl)
                                    mode = RadioMode.HOME
                                }
                                RadioAddress.Outcome.NotAnAddress -> addressNote = Strings.get(R.string.radio_not_an_address, "That is not a web address.")
                                RadioAddress.Outcome.Unreachable -> addressNote = Strings.get(R.string.radio_unreachable, "Nothing answered at that address.")
                                RadioAddress.Outcome.EmptyPlaylist -> addressNote = Strings.get(R.string.radio_empty_playlist, "That playlist names no stream.")
                                RadioAddress.Outcome.DoesNotPlay -> addressNote = Strings.get(R.string.radio_does_not_play, "Something answered, but it does not play. It was not kept.")
                            }
                        }
                    }
                    if (addressNote != null) {
                        TextMMD(addressNote!!, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}
