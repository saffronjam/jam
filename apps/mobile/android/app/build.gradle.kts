plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "dev.saffronjam.jam_mobile"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        val supportedAbis = mapOf("android-arm64" to "arm64-v8a", "android-x64" to "x86_64")
        val platforms = providers.gradleProperty("target-platform").orElse("android-arm64,android-x64")
        ndk {
            abiFilters.clear()
            abiFilters.addAll(platforms.get().split(",").mapNotNull(supportedAbis::get))
            require(abiFilters.isNotEmpty()) { "Jam requires a 64-bit Android target" }
        }
        applicationId = "dev.saffronjam.jam_mobile"
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}
