package com.kongeskog.music

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.LocalOverscrollConfiguration
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier

/** Full-width e-ink list with smooth drag/fling and no overscroll stretch. */
@Composable
fun ScrollList(
    modifier: Modifier = Modifier,
    state: LazyListState = rememberLazyListState(),
    content: LazyListScope.() -> Unit,
) {
    NoOverscroll {
        LazyColumn(modifier.fillMaxSize(), state = state, content = content)
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun NoOverscroll(content: @Composable () -> Unit) =
    CompositionLocalProvider(LocalOverscrollConfiguration provides null, content = content)
