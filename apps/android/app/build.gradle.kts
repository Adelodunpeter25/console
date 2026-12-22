import java.io.FileInputStream
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
    id("com.squareup.wire")
    id("io.sentry.android.gradle")
}

val localEnvFile = rootProject.file("../../.env.local")
val localEnv = if (localEnvFile.exists()) localEnvFile.readLines() else emptyList()

fun localEnvValue(key: String): String =
    (System.getenv(key) ?: localEnv.firstOrNull { it.startsWith("$key=") }?.substringAfter("="))
        .orEmpty()
        .trim()
val sentryDsn = localEnvValue("SENTRY_DSN_ANDROID")

val keystorePropertiesFile = rootProject.file("key.properties")
val keystoreProperties =
    Properties().apply {
        if (keystorePropertiesFile.exists()) {
            load(FileInputStream(keystorePropertiesFile))
        }
    }
val hasReleaseSigning =
    keystorePropertiesFile.exists() &&
        listOf("storeFile", "storePassword", "keyAlias", "keyPassword")
            .all { key -> !keystoreProperties.getProperty(key).isNullOrBlank() }

android {
    namespace = "com.console.mobile"
    compileSdkVersion("android-37.0")

    defaultConfig {
        applicationId = "com.console.mobile"
        minSdk = 26
        targetSdk = 36
        // CI passes the workflow run number so every published APK is newer
        // than the last; the in-app updater compares this with latest.json.
        versionCode = (project.findProperty("buildNumber") as String?)?.toInt() ?: 3
        versionName = "1.0.1"
        // Injected at build time; empty in forks without the local property.
        buildConfigField("String", "SENTRY_DSN", "\"$sentryDsn\"")

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        externalNativeBuild {
            cmake {
                cppFlags += "-std=c++17"
            }
        }
    }

    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = "3.22.1"
        }
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = rootProject.file(keystoreProperties["storeFile"] as String)
                storePassword = keystoreProperties["storePassword"] as String
                keyAlias = keystoreProperties["keyAlias"] as String
                keyPassword = keystoreProperties["keyPassword"] as String
            }
        }
    }

    buildTypes {
        // Filters set in defaultConfig are added to these, so each build type
        // names its own.
        debug {
            ndk {
                abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86", "x86_64")
            }
            // Installs side by side with the release app (com.console.mobile).
            applicationIdSuffix = ".dev"
            versionNameSuffix = "-dev"
            // Sign with the fixed release key when available so a debug build
            // replaces an earlier one instead of failing with
            // INSTALL_FAILED_UPDATE_INCOMPATIBLE — the auto-generated debug
            // key differs per machine.
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
        release {
            // CI builds libconsole_shared for arm64 only, so other ABIs would
            // only add megabytes to every update.
            ndk {
                abiFilters += "arm64-v8a"
            }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets {
        // The device player page has one source of truth: the server embeds
        // it, and the app ships a build-time copy as an asset.
        getByName("main") {
            assets.srcDir(layout.buildDirectory.dir("generated/devicePlayer"))
        }
        // Centralized unit tests live in apps/android/tests (single folder).
        // Keep the default src/test as well so IDE wizards still work.
        getByName("test") {
            kotlin.directories.addAll(listOf("../tests", "src/test/java", "src/test/kotlin"))
        }
        // Instrumented tests need a device (Cronet is a native library, so it
        // cannot run on the JVM). Flat folder alongside `tests/`, mirroring
        // the JVM suite's layout.
        getByName("androidTest") {
            java.srcDirs("../instrumented-tests", "src/androidTest/java", "src/androidTest/kotlin")
        }
    }

    packaging {
        resources {
            // The former "META-INF/versions/9/OSGI-INF/MANIFEST.MF" pickFirst was
            // removed with bcprov-jdk18on, which was the only jar in this graph
            // shipping that path. Re-add a pickFirst here if that ever changes.
        }
    }

    // Pin Compose compiler to the Kotlin version via the plugin
}

// Shared protobuf schema: Wire reads
// .proto directly; generated Kotlin lands in build/generated/source/wire and
// is never committed. oneof -> sealed class matches ChatModels' ActivityEvent.
wire {
    sourcePath {
        srcDir("../../../proto")
    }
    kotlin {
        oneofMode = "sealed_class"
    }
}

// Uploads ProGuard/R8 mappings for release builds so production stack traces
// are readable. The token is read from SENTRY_AUTH_TOKEN, never written here.
sentry {
    org = "adelodun-peter"
    projectName = "console-android"
    authToken = System.getenv("SENTRY_AUTH_TOKEN")
    includeProguardMapping = true
    autoUploadProguardMapping = System.getenv("SENTRY_AUTH_TOKEN") != null
    includeSourceContext = true
    tracingInstrumentation {
        enabled = false
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        freeCompilerArgs.add("-opt-in=androidx.compose.material3.ExperimentalMaterial3ExpressiveApi")
    }
}

gradle.taskGraph.whenReady {
    val releasePackagingTaskRequested =
        allTasks.any { task ->
            task.project == project &&
                task.name.endsWith("Release") &&
                (
                    task.name.startsWith("assemble") ||
                        task.name.startsWith("bundle") ||
                        task.name.startsWith("package")
                )
        }
    if (releasePackagingTaskRequested && !hasReleaseSigning) {
        // Allow debug CI to pass without signing; fail only when explicitly
        // packaging release. Keep message so local release builds are clear.
        throw GradleException("Missing android/key.properties for release signing")
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.02.01")
    implementation(composeBom)

    // QR scanning for the "Add Environment" sheet: the pairing code is
    // printed by the server, and a camera beats transcribing it.
    //
    // zxing-android-embedded is one dependency with its own capture activity
    // and permission handling, which is a lot less code than wiring CameraX
    // and an image analyser by hand.
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")

    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.navigation:navigation-compose:2.8.4")

    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.material3:material3:1.5.0-alpha15")
    implementation("com.composables:composeunstyled-modal-bottom-sheet:2.10.2")
    implementation("androidx.browser:browser:1.8.0")
    implementation("io.github.lyxnx.compose.ui:tabler-icons-android:3.31.0")
    implementation("com.valentinilk.shimmer:compose-shimmer:1.4.0")
    implementation("dev.chrisbanes.haze:haze:1.6.10")

    implementation("io.coil-kt.coil3:coil-compose:3.0.0")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.0.0")
    implementation("io.coil-kt.coil3:coil-svg:3.0.0")

    // Video/audio file previews: ExoPlayer streams /api/fs/file/media with
    // HTTP range support so large files stay seekable.
    implementation("androidx.media3:media3-exoplayer:1.6.1")
    implementation("androidx.media3:media3-ui:1.6.1")
    implementation("androidx.media3:media3-common:1.6.1")

    // Markdown parser (AST only, CommonMark + GFM) used by CustomMarkdown.
    implementation("org.jetbrains:markdown:0.7.9")

    // Code viewer — sora-editor read-only (Phase 4). Added now so viewer spike can compile.
    implementation("com.github.Adelodunpeter25:sora-editor:nested-scroll-7")
    // LaTeX typesetting: RaTeX, the same KaTeX-compatible Rust engine the desktop
    // client uses, so formulas look identical on both. Ships the native library
    // (arm64-v8a, armeabi-v7a, x86_64) and the KaTeX fonts.
    implementation("io.github.erweixin:ratex-android:0.1.15")
    // language-textmate artifact coordinates vary by publish; keep commented until Phase 4 spike
    // implementation("io.github.Rosemoe.sora-editor:language-textmate:0.21.1")

    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("androidx.security:security-crypto:1.1.0")

    // Wire protobuf runtime + Moshi JSON layer for wire types (see wire{} above).
    // kotlinx.serialization stays for persisted and non-wire types.
    implementation("com.squareup.wire:wire-runtime:7.0.4")
    implementation("com.squareup.wire:wire-moshi-adapter:7.0.4")
    implementation("com.squareup.moshi:moshi-kotlin:1.15.2")

    debugImplementation("androidx.compose.ui:ui-tooling")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlin:kotlin-test:2.4.20")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")
    testImplementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.7.3")
}

val copyDevicePlayer by tasks.registering(Copy::class) {
    from(rootProject.file("../server-go/internal/routes/device_player.html"))
    into(layout.buildDirectory.dir("generated/devicePlayer/devices"))
    rename { "player.html" }
}

val copyComputerPlayer by tasks.registering(Copy::class) {
    from(rootProject.file("../server-go/internal/routes/computer_player.html"))
    into(layout.buildDirectory.dir("generated/devicePlayer/computer"))
    rename { "player.html" }
}

val copyBrowserPlayer by tasks.registering(Copy::class) {
    from(rootProject.file("../server-go/internal/routes/browser_player.html"))
    into(layout.buildDirectory.dir("generated/devicePlayer/browser"))
    rename { "player.html" }
}

tasks.matching { it.name == "preBuild" }.configureEach {
    dependsOn(copyDevicePlayer)
    dependsOn(copyComputerPlayer)
    dependsOn(copyBrowserPlayer)
}
