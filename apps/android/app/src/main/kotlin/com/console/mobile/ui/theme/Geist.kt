package com.console.mobile.ui.theme

import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import com.console.mobile.R

/**
 * Geist, the app UI face shared with the desktop client. The static weights are
 * copied from apps/desktop/assets/fonts into res/font so both clients show the
 * same glyphs. [GeistMono] is for monospace UI chrome only — code blocks keep
 * JetBrains Mono (see ConsoleMonoFamily in Type.kt).
 */
val Geist: FontFamily =
    FontFamily(
        Font(R.font.geist_regular, FontWeight.Normal),
        Font(R.font.geist_medium, FontWeight.Medium),
        Font(R.font.geist_semibold, FontWeight.SemiBold),
        Font(R.font.geist_bold, FontWeight.Bold),
    )

val GeistMono: FontFamily =
    FontFamily(
        Font(R.font.geist_mono, FontWeight.Normal),
    )
