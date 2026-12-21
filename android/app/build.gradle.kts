plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.rushrome.browser"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.rushrome.browser"
        minSdk = 24
        targetSdk = 35
        versionCode = 3
        versionName = "0.3.0"
    }

    // One universal APK that installs on any phone, plus a smaller APK per
    // CPU type for people who know which one they need.
    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a", "x86_64")
            isUniversalApk = true
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // Signed with the debug key so it installs out of the box; use your
            // own key (signingConfigs) before publishing to a store.
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    // The ad blocker's domain list is shared with the desktop builds.
    sourceSets["main"].assets.srcDirs("../../assets/adblock")
    buildFeatures { buildConfig = true } // used by wry's generated Logger.kt
    packaging { jniLibs { useLegacyPackaging = false } }
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.webkit:webkit:1.12.1")
    implementation("androidx.lifecycle:lifecycle-process:2.8.7")
}
