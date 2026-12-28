package dev.orbidesk.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

/**
 * Synchronized 1:1 with `design/tokens.json` and `DESIGN_SYSTEM.md`.
 */
object OrbideskColors {
    val DarkCanvas = Color(0xFF0B0D11)
    val DarkSubtle = Color(0xFF12151C)
    val DarkElevated = Color(0xFF1A1E27)
    val DarkBorder = Color(0xFF262B36)
    val DarkTextPrimary = Color(0xFFF2F4F8)
    val DarkTextSecondary = Color(0xFFA1AAB8)

    val LightCanvas = Color(0xFFF7F8FA)
    val LightSubtle = Color(0xFFFFFFFF)
    val LightElevated = Color(0xFFEFF2F6)
    val LightBorder = Color(0xFFDCE1E9)
    val LightTextPrimary = Color(0xFF111827)
    val LightTextSecondary = Color(0xFF4B5563)

    val Accent = Color(0xFF3B82F6)
    val AccentFg = Color(0xFFFFFFFF)
    val Success = Color(0xFF22C55E)
    val Warning = Color(0xFFF59E0B)
    val Error = Color(0xFFEF4444)
}

private val DarkScheme = darkColorScheme(
    primary = OrbideskColors.Accent,
    onPrimary = OrbideskColors.AccentFg,
    background = OrbideskColors.DarkCanvas,
    onBackground = OrbideskColors.DarkTextPrimary,
    surface = OrbideskColors.DarkSubtle,
    onSurface = OrbideskColors.DarkTextPrimary,
    surfaceVariant = OrbideskColors.DarkElevated,
    onSurfaceVariant = OrbideskColors.DarkTextSecondary,
    outline = OrbideskColors.DarkBorder,
    error = OrbideskColors.Error,
)

private val LightScheme = lightColorScheme(
    primary = OrbideskColors.Accent,
    onPrimary = OrbideskColors.AccentFg,
    background = OrbideskColors.LightCanvas,
    onBackground = OrbideskColors.LightTextPrimary,
    surface = OrbideskColors.LightSubtle,
    onSurface = OrbideskColors.LightTextPrimary,
    surfaceVariant = OrbideskColors.LightElevated,
    onSurfaceVariant = OrbideskColors.LightTextSecondary,
    outline = OrbideskColors.LightBorder,
    error = OrbideskColors.Error,
)

@Composable
fun OrbideskTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (darkTheme) DarkScheme else LightScheme,
        content = content,
    )
}
