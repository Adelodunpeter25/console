// Top-level build file — see app/build.gradle.kts for all configuration.
plugins {
    // version catalog would live here; keeping deps inline in app/build.gradle.kts for v1
    id("com.android.application") version "9.1.0" apply false
    id("org.jetbrains.kotlin.android") version "2.4.20" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.20" apply false
    id("org.jetbrains.kotlin.plugin.serialization") version "2.4.20" apply false
    id("com.squareup.wire") version "7.0.4" apply false
    id("com.google.gms.google-services") version "4.4.4" apply false
    // Sentry Gradle plugin: uploads R8 mappings so release stack traces are
    // readable. The DSN is supplied via a local property, never committed.
    id("io.sentry.android.gradle") version "6.29.0" apply false
}
