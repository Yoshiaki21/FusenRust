package com.gskraft.fusen.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext

/** ダークテーマか（付箋の色をダーク用にするため） */
val LocalDarkTheme = staticCompositionLocalOf { false }

/** Material 3 のテーマ。Pixel なので壁紙の色（ダイナミックカラー）を使う */
@Composable
fun FusenTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val context = LocalContext.current
    val scheme = when {
        dark -> runCatching { dynamicDarkColorScheme(context) }.getOrDefault(darkColorScheme())
        else -> runCatching { dynamicLightColorScheme(context) }.getOrDefault(lightColorScheme())
    }
    CompositionLocalProvider(LocalDarkTheme provides dark) {
        MaterialTheme(colorScheme = scheme, content = content)
    }
}
