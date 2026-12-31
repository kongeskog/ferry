package com.kongeskog.music

import android.content.Context
import android.media.AudioAttributes
import android.os.VibrationEffect
import android.os.VibratorManager
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import com.mudita.mmd.components.buttons.ButtonMMD
import com.mudita.mmd.components.buttons.OutlinedButtonMMD
import com.mudita.mmd.components.nav_bar.NavigationBarDefaultsMMD
import com.mudita.mmd.components.text.TextMMD
import com.mudita.mmd.components.top_app_bar.TopAppBarMMD
import androidx.compose.ui.res.stringResource

/** Resource lookup for non-composable helpers; falls back to English in JVM tests. */
object Strings {
    private var app: Context? = null

    fun init(context: Context) {
        app = context.applicationContext
    }

    val ready: Boolean get() = app != null

    fun get(id: Int, fallback: String, vararg args: Any): String {
        val ctx = app ?: return fallback
        return if (args.isEmpty()) ctx.getString(id) else ctx.getString(id, *args)
    }
}

/** False while the app is in the background, so nothing ticks or redraws off-screen. */
val LocalResumed = compositionLocalOf { true }

val RowHeight = 72.dp
val Gutter = 16.dp
val ActionTileWidth = 56.dp
val ActionTileHeight = 48.dp

/** Crisp tactile buzz tuned for the Kompakt's on/off ERM motor (API 31 safe). */
@Suppress("DEPRECATION")
fun hapticBuzz(context: Context, durationMs: Long = 80L) {
    try {
        val vm = context.getSystemService(VibratorManager::class.java) ?: return
        val vibrator = vm.defaultVibrator
        if (!vibrator.hasVibrator()) return
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        vibrator.vibrate(
            VibrationEffect.createOneShot(durationMs, VibrationEffect.DEFAULT_AMPLITUDE),
            attrs,
        )
    } catch (_: Exception) {
    }
}

/**
 * Text where every digit sits in a fixed-width cell. Digits never jitter sideways as a
 * timer ticks, so only the pixels of the digit that changed need to flip on e-ink.
 */
@Composable
fun FixedDigits(
    text: String,
    size: TextUnit,
    modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Medium,
) {
    val density = LocalDensity.current
    val digit = with(density) { (size * 0.60f).toDp() }
    val separator = with(density) { (size * 0.30f).toDp() }
    Row(
        modifier,
        horizontalArrangement = Arrangement.Start,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        text.forEach { c ->
            Box(
                Modifier.width(if (c.isDigit()) digit else separator),
                contentAlignment = Alignment.Center,
            ) {
                TextMMD(c.toString(), fontSize = size, fontWeight = weight, maxLines = 1, softWrap = false)
            }
        }
    }
}

/** Mudita's signature 1px dotted list divider (2px dot, 2px gap), matching stock Kompakt apps. */
@Composable
fun DottedDivider(modifier: Modifier = Modifier, inset: Dp = Gutter) {
    Canvas(
        modifier
            .fillMaxWidth()
            .height(1.dp)
            .padding(horizontal = inset),
    ) {
        drawLine(
            color = Color.Black,
            start = Offset(0f, size.height / 2f),
            end = Offset(size.width, size.height / 2f),
            strokeWidth = 1f,
            pathEffect = PathEffect.dashPathEffect(floatArrayOf(2f, 2f)),
        )
    }
}

/** Crisp 2px (~1.5dp) structural divider for top bars, mini-player, and bottom navigation. */
@Composable
fun SolidRule(modifier: Modifier = Modifier) {
    Canvas(modifier.fillMaxWidth().height(1.5.dp)) {
        drawLine(
            color = Color.Black,
            start = Offset(0f, size.height / 2f),
            end = Offset(size.width, size.height / 2f),
            strokeWidth = 2f,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AppBar(
    title: String,
    onBack: (() -> Unit)? = null,
    showRule: Boolean = true,
    actions: @Composable () -> Unit = {},
) {
    Column(Modifier.fillMaxWidth().background(Color.White)) {
        TopAppBarMMD(
            title = {
                TextMMD(
                    title,
                    style = MaterialTheme.typography.titleLarge,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            navigationIcon = {
                if (onBack != null) {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), tint = Color.Black)
                    }
                }
            },
            actions = { actions() },
            showDivider = false,
        )
        if (showRule) SolidRule()
    }
}

/** Pure-monochrome bottom nav bar with a bold selected label and a thicker 6dp (8px) underline. */
@Composable
fun BottomNavBar(content: @Composable RowScope.() -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(Color.White)
            .windowInsetsPadding(NavigationBarDefaultsMMD.windowInsets)
            .height(80.dp),
        verticalAlignment = Alignment.Bottom,
        content = content,
    )
}

@Composable
fun RowScope.BottomNavItem(
    selected: Boolean,
    onClick: () -> Unit,
    icon: ImageVector,
    label: String,
) {
    Box(
        modifier = Modifier
            .weight(1f)
            .fillMaxHeight()
            .selectable(
                selected = selected,
                onClick = onClick,
                role = Role.Tab,
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ),
    ) {
        Column(
            modifier = Modifier
                .align(Alignment.Center)
                .padding(bottom = 4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                modifier = Modifier.size(24.dp),
                tint = Color.Black,
            )
            Spacer(Modifier.height(6.dp))
            TextMMD(
                text = label,
                style = MaterialTheme.typography.labelMedium,
                fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
                color = Color.Black,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (selected) {
            Box(
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .height(6.dp)
                    .background(Color.Black),
            )
        }
    }
}

/** A filled black button when selected, a crisp outlined button otherwise. */
@Composable
fun ChoiceButton(
    text: String,
    selected: Boolean,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val padding = PaddingValues(horizontal = 4.dp)
    if (selected) {
        ButtonMMD(onClick, modifier.height(48.dp), contentPadding = padding) {
            TextMMD(text, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
        }
    } else {
        OutlinedButtonMMD(onClick, modifier.height(48.dp), contentPadding = padding) {
            TextMMD(text, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
        }
    }
}

/** Uniform 56x48dp monochrome icon toggle: solid black fill when active, white with border when inactive. */
@Composable
fun IconToggleButton(
    icon: ImageVector,
    contentDescription: String,
    active: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier = modifier
            .width(ActionTileWidth)
            .height(ActionTileHeight)
            .background(if (active) Color.Black else Color.White, RoundedCornerShape(8.dp))
            .border(BorderStroke(1.5.dp, Color.Black), RoundedCornerShape(8.dp))
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onClick,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = if (active) Color.White else Color.Black,
            modifier = Modifier.size(24.dp),
        )
    }
}

@Composable
fun PrimaryButton(
    text: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    ButtonMMD(onClick, modifier.height(52.dp), enabled) {
        TextMMD(text, style = MaterialTheme.typography.titleMedium, maxLines = 1)
    }
}

@Composable
fun SecondaryButton(
    text: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    OutlinedButtonMMD(onClick, modifier.height(52.dp), enabled) {
        TextMMD(text, style = MaterialTheme.typography.titleMedium, maxLines = 1)
    }
}

@Composable
fun EmptyNote(
    text: String,
    modifier: Modifier = Modifier,
    action: String? = null,
    onAction: () -> Unit = {},
) {
    Column(
        modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        TextMMD(
            text,
            Modifier.fillMaxWidth(),
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyMedium,
        )
        if (action != null) {
            Spacer(Modifier.height(16.dp))
            OutlinedButtonMMD(onAction, Modifier.fillMaxWidth().height(52.dp)) {
                TextMMD(action, style = MaterialTheme.typography.titleMedium, maxLines = 1)
            }
        }
    }
}
