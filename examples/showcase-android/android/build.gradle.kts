// The showcase as an Android app. The native library comes from
// ../build.sh, which puts it in src/main/jniLibs before calling Gradle.
plugins {
    id("com.android.application") version "9.2.1"
}

android {
    namespace = "dev.rustglass.showcase"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.rustglass.showcase"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.4.0"
        // Phones, and the x86_64 emulator when build.sh made a library for it.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // A test app: signed with the debug key so it installs directly.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    // GlassActivity ships with the library.
    sourceSets["main"].java.directories.add("../../../crates/rust-glass/android/java")

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging { jniLibs { useLegacyPackaging = false } }
}

dependencies {
    // The version android-activity 0.6 is written for.
    implementation("androidx.games:games-activity:4.4.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.core:core:1.16.0")
}
